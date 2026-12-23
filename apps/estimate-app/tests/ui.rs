//! Drives the real window (headless): pick a symbol, correct the count by hand, calibrate the
//! scale and measure a run. Set `TAKEOFF_SHOTS=<dir>` to save screenshots along the way.

use std::path::PathBuf;

use egui_kittest::{Harness, kittest::Queryable};
use estimate_app::{App, Dialog, Mode, Named, RegionDraw, Scope, ShapeKind, Tool};
use takeoff::job::Kind;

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

/// The same sheet with lettering: two `LP-1` tags, a scale note and a sheet number in the
/// corner. As a revision, the third symbol is gone and a line is new.
fn lettered(revision: bool) -> Vec<u8> {
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    let third = if revision {
        "300 150 m 380 150 l S\n".to_string()
    } else {
        symbol_at(250.0, 220.0)
    };
    let content = format!(
        "{}{}{third}0.5 w 40 60 m 240 60 l 240 150 l S\n\
         BT /F1 8 Tf 1 0 0 1 300 270 Tm (LP-1) Tj ET\n\
         BT /F1 8 Tf 1 0 0 1 340 270 Tm (LP-1) Tj ET\n\
         BT /F1 8 Tf 1 0 0 1 300 255 Tm (LP-12) Tj ET\n\
         BT /F1 6 Tf 1 0 0 1 230 8 Tm (SCALE: 1\" = 10') Tj ET\n\
         BT /F1 14 Tf 1 0 0 1 340 8 Tm (E-101) Tj ET\n",
        symbol_at(50.0, 200.0),
        symbol_at(150.0, 200.0),
    );
    pdf_bytes(font, &content)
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

fn screen(h: &Harness<'static, App>, p: [f64; 2]) -> egui::Pos2 {
    h.state().view.to_screen(p)
}

fn click(h: &mut Harness<'static, App>, p: [f64; 2]) {
    let pos = screen(h, p);
    h.hover_at(pos);
    h.run_steps(1);
    h.drag_at(pos);
    h.run_steps(1);
    h.drop_at(pos);
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, App>, a: [f64; 2], b: [f64; 2]) {
    let (a, b) = (screen(h, a), screen(h, b));
    h.hover_at(a);
    h.run_steps(1);
    h.drag_at(a);
    h.run_steps(1);
    h.hover_at(b);
    h.run_steps(2);
    h.drop_at(b);
    h.run_steps(2);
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

#[test]
fn count_correct_calibrate_and_measure() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("E-101.pdf");
    std::fs::write(&pdf, drawing()).unwrap();

    let file = pdf.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[file]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    assert_eq!(h.state().job.sheets.len(), 1);
    let sheet = h.state().current.unwrap();
    shot(&mut h, "1-open");

    // Pick the first symbol by dragging a box around it: it is counted on the sheet.
    h.state_mut().set_tool(Tool::Symbol);
    let (a, b) = (screen(&h, [47.0, 87.0]), screen(&h, [63.0, 111.0]));
    h.hover_at(a);
    h.run_steps(1);
    h.drag_at(a);
    h.run_steps(1);
    h.hover_at(b);
    h.run_steps(2);
    h.drop_at(b);
    h.run_steps(2);
    settle(&mut h, "the count", |a| {
        !a.busy() && !a.job.items.is_empty()
    });
    let item = h.state().active.unwrap();
    assert_eq!(
        h.state().job.summary().count_total(item),
        3,
        "{}",
        h.state().status
    );
    // A new item asks for its name in its row: typing replaces the default, Enter applies it.
    assert_eq!(
        h.state().rename.as_ref().map(|r| r.what),
        Some(Named::Item(item))
    );
    h.run_steps(2);
    h.event(egui::Event::Text("Relay".into()));
    h.run_steps(2);
    shot(&mut h, "2-naming");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().rename.is_none());
    assert_eq!(h.state().job.item(item).unwrap().name, "Relay");
    // Sheets are renamed the same way; Undo covers it.
    h.state_mut().start_rename(Named::Sheet(sheet));
    h.run_steps(2);
    h.event(egui::Event::Text("E-101 Power plan".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().job.sheet(sheet).unwrap().name, "E-101 Power plan");
    h.state_mut().undo();
    assert_eq!(h.state().job.sheet(sheet).unwrap().name, "E-101");
    h.state_mut().redo();
    shot(&mut h, "2-counted");

    // Add / remove: click a hit to stop counting it, click empty paper to add one.
    h.state_mut().set_tool(Tool::Count);
    click(&mut h, [155.0, 95.0]);
    assert_eq!(
        h.state().job.summary().count_total(item),
        2,
        "{}",
        h.state().status
    );
    click(&mut h, [330.0, 200.0]);
    click(&mut h, [360.0, 200.0]);
    let row = h.state().job.summary().counts[0].clone();
    assert_eq!(
        (row.found, row.added, row.excluded, row.total),
        (2, 2, 1, 4)
    );
    // Clicking a manual mark removes it; undo brings it back.
    click(&mut h, [360.0, 200.0]);
    assert_eq!(h.state().job.summary().count_total(item), 3);
    h.state_mut().undo();
    assert_eq!(h.state().job.summary().count_total(item), 4);
    // Hand-added marks are boxes of the symbol's size, like found ones. Dragging one moves it.
    let marks = |a: &App| a.job.item(item).unwrap().count().unwrap().marks.clone();
    let added = marks(h.state())
        .into_iter()
        .find(|m| !m.auto && (m.at[0] - 330.0).abs() < 0.5)
        .expect("the added mark");
    assert!(added.rect.is_some());
    let (from, to) = (screen(&h, [331.0, 201.0]), screen(&h, [301.0, 181.0]));
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    h.hover_at(to);
    h.run_steps(2);
    assert!(h.state().moving.is_some());
    h.drop_at(to);
    h.run_steps(2);
    let moved = marks(h.state())
        .into_iter()
        .find(|m| m.id == added.id)
        .unwrap();
    assert!(
        (moved.at[0] - added.at[0] + 30.0).abs() < 0.5
            && (moved.at[1] - added.at[1] + 20.0).abs() < 0.5,
        "{:?}",
        moved.at
    );
    assert_eq!(h.state().job.summary().count_total(item), 4);
    shot(&mut h, "3-corrected");

    // Calibrate on the 72-point dimension line: clicks snap to its ends.
    h.state_mut().set_tool(Tool::Calibrate);
    click(&mut h, [301.0, 259.0]);
    click(&mut h, [371.0, 261.0]);
    let (a, b) = match &h.state().dialog {
        Some(Dialog::Calibrate { a, b, .. }) => (*a, *b),
        _ => panic!("the calibration dialog should be open"),
    };
    assert_eq!((a, b), ([300.0, 260.0], [372.0, 260.0]));
    shot(&mut h, "4-calibrate");
    h.state_mut().dialog = None;
    assert!(h.state_mut().apply_calibration(a, b, "18ft", Scope::Sheet));

    // Measure the L-shaped run by clicking its corners, then Enter.
    h.state_mut().set_tool(Tool::Measure);
    click(&mut h, [41.0, 241.0]);
    click(&mut h, [239.0, 239.0]);
    click(&mut h, [240.5, 151.0]);
    shot(&mut h, "5-measuring");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let s = h.state().job.summary();
    assert_eq!(s.lengths.len(), 1, "{}", h.state().status);
    // 200 + 90 points at 72 points = 18 ft.
    assert!(
        (s.lengths[0].length.unwrap() - 72.5).abs() < 1e-6,
        "{:?}",
        s.lengths[0]
    );

    // Clicking the last point again finishes a run too.
    click(&mut h, [41.0, 241.0]);
    click(&mut h, [239.0, 239.0]);
    assert_eq!(h.state().measure.len(), 2);
    click(&mut h, [239.0, 239.0]);
    assert!(h.state().measure.is_empty());
    assert_eq!(h.state().job.summary().lengths[0].runs, 2);
    h.state_mut().undo();
    assert_eq!(h.state().job.summary().lengths[0].runs, 1);

    // Trace the same run from the linework: same length, added as a second run.
    h.state_mut().set_tool(Tool::Trace);
    click(&mut h, [140.0, 240.0]);
    let s = h.state().job.summary();
    assert_eq!(s.lengths[0].runs, 2, "{}", h.state().status);
    assert!((s.lengths[0].length.unwrap() - 145.0).abs() < 1e-6);
    // Give the first measurement a name of its own: it is on the sheet and in the export.
    let length = h.state().active.unwrap();
    let run = h.state().job.item(length).unwrap().length().unwrap().runs[0].id;
    h.state_mut().name_run(length, run, "Feeder to MCC-1");
    h.run_steps(2);
    assert!(
        h.state()
            .job
            .csv()
            .contains("Feeder to MCC-1,Length 1,E-101 Power plan,72.50,ft,"),
        "{}",
        h.state().job.csv()
    );
    shot(&mut h, "6-measured");

    // Dark sheet: the paper turns dark, and back.
    let paper = |h: &mut Harness<'static, App>| {
        h.run_steps(2);
        let at = screen(h, [8.0, 8.0]);
        let image = h.render().expect("renders");
        let scale = image.width() as f32 / 1400.0;
        image
            .get_pixel((at.x * scale) as u32, (at.y * scale) as u32)
            .0
    };
    assert!(paper(&mut h)[0] > 240);
    h.state_mut().set_dark(true);
    settle(&mut h, "the dark sheet", |a| a.view.rendered());
    let px = paper(&mut h);
    assert!(px[0] < 40 && px[1] < 40 && px[2] < 40, "{px:?}");
    shot(&mut h, "7-dark");
    h.state_mut().set_dark(false);
    settle(&mut h, "the light sheet", |a| a.view.rendered());
    assert!(paper(&mut h)[0] > 240);

    // The Measure entry is a menu: Line, Area and Volume, each shape under the last two.
    h.get_by_label("Measure: line ⏷").click();
    h.run_steps(3);
    h.get_by_label("Area ⏵").click();
    h.run_steps(3);
    shot(&mut h, "8-menu");
    h.get_by_label("Rectangle").click();
    h.run_steps(3);
    assert_eq!(h.state().mode, Mode::Area(ShapeKind::Rectangle));
    assert_eq!(h.state().tool, Tool::Measure);

    // An area: two corners. 80 by 40 points at 4 points to the foot is 20 ft by 10 ft.
    click(&mut h, [280.0, 100.0]);
    assert_eq!(h.state().measure.len(), 1);
    click(&mut h, [360.0, 140.0]);
    let area = h.state().active.unwrap();
    assert_eq!(h.state().job.item(area).unwrap().what(), Kind::Area);
    let total = h.state().job.summary().area_total(area).0;
    assert!((total - 200.0).abs() < 0.2, "{total} {}", h.state().status);

    // A volume: a circle from its centre to its edge, then the depth is asked for.
    h.state_mut().set_mode(Mode::Volume(ShapeKind::Circle));
    click(&mut h, [100.0, 150.0]);
    click(&mut h, [100.0, 170.0]);
    let outline = match &h.state().dialog {
        Some(Dialog::Depth { outline, .. }) => outline.clone(),
        _ => panic!("the height or depth should be asked for"),
    };
    h.run_steps(2);
    shot(&mut h, "9-depth");
    // Something that isn't a length is refused and the prompt stays.
    assert!(!h.state_mut().add_shape(outline, Some("deep")));
    h.event(egui::Event::Text("2ft".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.is_none(), "{}", h.state().status);
    let volume = h.state().active.unwrap();
    assert_eq!(h.state().job.item(volume).unwrap().what(), Kind::Volume);
    // Radius 5 ft, 2 ft deep.
    let total = h.state().job.summary().area_total(volume).0;
    let want = std::f64::consts::PI * 25.0 * 2.0;
    assert!((total - want).abs() < 0.5, "{total} {}", h.state().status);
    shot(&mut h, "9-shapes");

    // A shape is selected by clicking inside it, and Delete removes it.
    h.state_mut().set_tool(Tool::Select);
    click(&mut h, [320.0, 120.0]);
    assert_eq!(h.state().selected.map(|s| s.0), Some(area));
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert!(h.state().job.summary().area_total(area).0 == 0.0);
    h.state_mut().undo();
    h.state_mut().active = Some(length);
    h.state_mut().mode = Mode::Line;

    // Hiding an item takes it off the sheet (and out of reach of Select) but not out of the
    // quantities; working on it again shows it.
    h.state_mut().set_hidden(area, true);
    h.run_steps(2);
    shot(&mut h, "10-hidden");
    assert!((h.state().job.summary().area_total(area).0 - 200.0).abs() < 0.2);
    click(&mut h, [320.0, 120.0]);
    assert_eq!(h.state().selected, None);
    h.state_mut().active = Some(area);
    h.state_mut().set_mode(Mode::Area(ShapeKind::Square));
    click(&mut h, [20.0, 20.0]);
    click(&mut h, [30.0, 28.0]);
    assert!(!h.state().job.item(area).unwrap().hidden);
    h.state_mut().undo();

    // Find symbols: the three copies of the drawing's symbol are offered, and added with their
    // count as one undo step.
    let before = h.state().job.items.len();
    h.state_mut().find_symbols();
    settle(&mut h, "the symbol search", |a| !a.finding());
    let found = match &h.state().dialog {
        Some(Dialog::Found { list, .. }) => list.iter().map(|f| f.count()).collect::<Vec<_>>(),
        _ => panic!("the found symbols should be offered: {}", h.state().status),
    };
    assert_eq!(found, vec![3]);
    h.run_steps(2);
    shot(&mut h, "11-found");
    h.get_by_label("Add 1 as counts").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().job.items.len(), before + 1);
    let new = h.state().job.items.last().unwrap().id;
    assert_eq!(h.state().job.summary().count_total(new), 3);
    h.state_mut().undo();
    assert_eq!(h.state().job.items.len(), before);
    h.state_mut().set_tool(Tool::Select);
    h.state_mut().active = Some(length);
    h.state_mut().mode = Mode::Line;

    // Select the run and delete it.
    h.state_mut().set_tool(Tool::Select);
    click(&mut h, [100.0, 240.0]);
    assert!(h.state().selected.is_some());
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(h.state().job.summary().lengths[0].runs, 1);

    // Save, reopen: the takeoff comes back as it was.
    let job = dir.join("takeoff.json");
    assert!(h.state_mut().save_job(&job));
    let saved = h.state().job.clone();
    // A dialog still on screen belongs to the takeoff being replaced: it is not left to be
    // applied to the one opened.
    h.state_mut().dialog = Some(Dialog::Found {
        list: Vec::new(),
        left_out: vec![sheet],
    });
    h.state_mut().open_job(&job);
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().job, saved);
    assert_eq!(h.state().current, Some(sheet));
    std::fs::remove_dir_all(&dir).ok();
}

/// A circle of radius `r` about (`x`, `y`), as four curves.
fn circle(x: f64, y: f64, r: f64) -> String {
    let k = 0.552_284_75 * r;
    let (l, rt, b, t) = (x - r, x + r, y - r, y + r);
    format!(
        "{rt} {y} m {rt} {} {} {t} {x} {t} c {} {t} {l} {} {l} {y} c {l} {} {} {b} {x} {b} c {} {b} {rt} {} {rt} {y} c h S\n",
        y + k,
        x + k,
        x - k,
        y + k,
        y - k,
        x - k,
        x + k,
        y - k,
    )
}

/// A 600×400 plan on a column grid: vertical grid lines at the given x with their bubbles along
/// the top, lines A, B and C across with theirs down the left, and the symbol at each place.
fn plan(across: &[(&str, f64)], symbols: &[f64]) -> Vec<u8> {
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    let mut content = String::from("0.5 w\n");
    let name = |text: &str, x: f64, y: f64| {
        format!(
            "BT /F1 10 Tf 1 0 0 1 {} {} Tm ({text}) Tj ET\n",
            x - 2.8 * text.len() as f64,
            y - 3.6
        )
    };
    for (text, x) in across {
        content += &circle(*x, 360.0, 12.0);
        content += &name(text, *x, 360.0);
        content += &format!("{x} 348 m {x} 30 l S\n");
    }
    for (text, y) in [("A", 300.0), ("B", 180.0), ("C", 80.0)] {
        content += &circle(40.0, y, 12.0);
        content += &name(text, 40.0, y);
        content += &format!("52 {y} m 570 {y} l S\n");
    }
    for x in symbols {
        content += &symbol_at(*x, 200.0);
    }
    pdf_bytes_sized(600.0, 400.0, font, &content)
}

/// What two sheets both show is found from their column lines and left out of the count.
#[test]
fn parts_drawn_on_two_sheets_are_found_from_the_column_lines() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui-grids-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The west sheet shows grids 1 to 4, the east one 3 to 5: between 3 and 4 is on both, and
    // so is the symbol there.
    let (west, east) = (dir.join("E-101.pdf"), dir.join("E-102.pdf"));
    std::fs::write(
        &west,
        plan(
            &[("1", 100.0), ("2", 250.0), ("3", 400.0), ("4", 520.0)],
            &[150.0, 450.0],
        ),
    )
    .unwrap();
    std::fs::write(
        &east,
        plan(&[("3", 100.0), ("4", 220.0), ("5", 400.0)], &[150.0, 300.0]),
    )
    .unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[west, east]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    let (first, second) = (h.state().job.sheets[0].id, h.state().job.sheets[1].id);

    // The symbol is counted twice on each sheet: four, one of them twice.
    h.state_mut().set_tool(Tool::Symbol);
    h.state_mut().pick_symbol([147.0, 187.0, 163.0, 211.0]);
    settle(&mut h, "the count", |a| !a.busy());
    h.state_mut().rename = None;
    let item = h.state().active.unwrap();
    assert_eq!(h.state().job.summary().count_total(item), 4);

    // Regions ▸ Find what is drawn twice: the part of the second sheet between grids 3 and 4.
    h.get_by_label("Regions ⏷").click();
    h.run_steps(3);
    h.get_by_label("Find what is drawn twice…").click();
    settle(&mut h, "the column lines", |a| {
        matches!(a.dialog, Some(Dialog::Overlaps { .. }))
    });
    let Some(Dialog::Overlaps { list }) = &h.state().dialog else {
        unreachable!()
    };
    assert_eq!(list.len(), 1);
    let offer = list[0].clone();
    assert!(offer.apply);
    assert_eq!((offer.found.sheet, offer.found.other), (second, first));
    assert_eq!(offer.grids(), "3–4 × A–C");
    let r = offer.found.rect;
    assert!(
        (r[0] - 97.0).abs() < 0.1 && (r[2] - 223.0).abs() < 0.1,
        "{r:?}"
    );
    assert_eq!(h.state().job.counted_inside(second, r), 1);
    h.get_by_label("E-102: grids 3–4 × A–C");
    h.get_by_label("1 counted");

    // Show: the second sheet, with the box offered on it.
    h.get_by_label("Show").click();
    settle(&mut h, "the second sheet", |a| {
        a.current == Some(second) && a.page().is_some() && a.view.rendered()
    });
    shot(&mut h, "30-overlap-offered");

    // Leave it out: the symbol is counted once, and the box is an ordinary region.
    h.get_by_label("Leave out 1").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().job.summary().count_total(item), 3);
    assert_eq!(h.state().job.regions.len(), 1);
    assert_eq!(h.state().job.regions[0].sheet, second);
    assert!(
        h.state().status.contains("1 counted symbol fewer"),
        "{}",
        h.state().status
    );
    shot(&mut h, "31-overlap-left-out");

    // Looking again offers nothing new; undo puts the count back.
    h.state_mut().find_overlaps();
    settle(&mut h, "the column lines again", |a| !a.overlapping());
    assert!(h.state().dialog.is_none());
    assert!(
        h.state().status.starts_with("No two sheets"),
        "{}",
        h.state().status
    );
    h.state_mut().undo();
    assert_eq!(h.state().job.summary().count_total(item), 4);
    assert!(h.state().job.regions.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

/// Holding Shift holds a magnifier up under the pointer; a shortcut does not.
#[test]
fn shift_holds_up_a_magnifier() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui-lens-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("E-101.pdf");
    std::fs::write(&pdf, drawing()).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[pdf]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    // Over the third symbol.
    let at = screen(&h, [256.0, 76.0]);
    h.hover_at(at);
    h.run_steps(2);
    assert!(!h.state().view.magnifying());

    // Held: the magnifier comes up, and what is under it is rendered for it. The key itself
    // arrives as a key press, as it does from a real keyboard.
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.event(egui::Event::Key {
        key: egui::Key::ShiftLeft,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
        repeat: false,
        physical_key: Some(egui::Key::ShiftLeft),
    });
    settle(&mut h, "the magnifier", |a| a.view.magnifying());
    settle(&mut h, "its render", |a| a.view.lens_sharp());
    shot(&mut h, "magnifier");
    // The view is as it was, and scrolling sets the magnifier, not the view.
    let (zoom, power) = (h.state().view.zoom, h.state().view.lens_power);
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run_steps(2);
    assert_eq!(h.state().view.zoom, zoom);
    assert!(h.state().view.lens_power > power);
    // It follows the pointer.
    h.hover_at(at + egui::vec2(-300.0, 320.0));
    settle(&mut h, "its render there", |a| a.view.lens_sharp());

    // A key with Shift is typing: the magnifier goes, and stays away until Shift is let go.
    h.event(egui::Event::Key {
        key: egui::Key::Y,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
        repeat: false,
        physical_key: None,
    });
    h.run_steps(2);
    assert!(!h.state().view.magnifying());
    std::thread::sleep(std::time::Duration::from_millis(200));
    h.run_steps(2);
    assert!(!h.state().view.magnifying());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    settle(&mut h, "the magnifier again", |a| a.view.magnifying());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
    assert!(!h.state().view.magnifying());

    // Points can be set as close together as the magnifier shows them: four points of the
    // screen apart is another point with it up, and the last point clicked again without.
    h.state_mut().set_tool(Tool::Measure);
    let a = h.state().view.to_page(at + egui::vec2(-200.0, 200.0));
    let b = h.state().view.to_page(at + egui::vec2(-196.0, 200.0));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    click(&mut h, a);
    click(&mut h, b);
    assert_eq!(h.state().measure.len(), 1, "too near to be another point");
    h.event(egui::Event::ModifiersChanged(
        egui::Modifiers::ALT | egui::Modifiers::SHIFT,
    ));
    h.hover_at(screen(&h, b));
    settle(&mut h, "the magnifier while measuring", |a| {
        a.view.magnifying()
    });
    click(&mut h, b);
    assert_eq!(
        h.state().measure.len(),
        2,
        "a point of its own in the magnifier"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// The settings window sets the key for each thing; a key press does one thing only.
#[test]
fn keys_are_chosen_in_settings() {
    use estimate_app::keys::Action;
    let dir = std::env::temp_dir().join(format!("takeoff-ui-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("E-101.pdf");
    std::fs::write(&pdf, drawing()).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[pdf]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    h.get_by_label("Settings").click();
    h.run_steps(3);
    assert!(h.state().settings_open);
    shot(&mut h, "settings");

    // F for Select: Fit loses it and keeps its other key.
    h.state_mut().choosing = Some((Action::Select, 0));
    h.run_steps(1);
    shot(&mut h, "settings-choosing");
    h.key_press(egui::Key::F);
    h.run_steps(2);
    assert_eq!(h.state().choosing, None);
    assert_eq!(h.state().keys.label(Action::Select), "F");
    assert_eq!(h.state().keys.label(Action::Fit), "0");
    shot(&mut h, "settings-lost");
    h.key_press(egui::Key::C);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Count);
    h.key_press(egui::Key::V);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Count, "V is no longer a key");
    h.key_press(egui::Key::F);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Select);

    // The keys that keep their jobs are refused, and Esc leaves the choice as it was
    // without doing what Esc does.
    h.key_press(egui::Key::C);
    h.run_steps(2);
    h.state_mut().choosing = Some((Action::Select, 1));
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().choosing, Some((Action::Select, 1)));
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().choosing, None);
    assert_eq!(h.state().keys.label(Action::Select), "F");
    assert_eq!(h.state().tool, Tool::Count);

    // The magnifier on Ctrl instead: the modifier itself is the key pressed.
    h.state_mut().choosing = Some((Action::Magnify, 0));
    h.event(egui::Event::Key {
        key: egui::Key::ControlLeft,
        pressed: true,
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        repeat: false,
        physical_key: Some(egui::Key::ControlLeft),
    });
    h.run_steps(2);
    // Ctrl and Cmd are one key to the app, written as Cmd on a Mac.
    let ctrl = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    assert_eq!(h.state().keys.label(Action::Magnify), ctrl);
    assert_eq!(h.state().keys.label(Action::Square), "Shift");
    h.state_mut().settings_open = false;
    let at = screen(&h, [256.0, 76.0]);
    h.hover_at(at);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.run_steps(2);
    std::thread::sleep(std::time::Duration::from_millis(200));
    h.run_steps(2);
    assert!(!h.state().view.magnifying(), "Shift no longer magnifies");
    h.event(egui::Event::ModifiersChanged(
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    ));
    settle(&mut h, "the magnifier on Ctrl", |a| a.view.magnifying());
    std::fs::remove_dir_all(&dir).ok();
}

/// Zoomed in, the sheet is drawn sharply from tiles that stay while it is panned.
#[test]
fn sharp_tiles_are_kept_while_panning() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui-tiles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("E-101.pdf");
    std::fs::write(&pdf, drawing()).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[pdf]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    // Fitted to the window, the whole-page render is enough.
    assert!(!h.state().view.sharp());
    assert_eq!(h.state().view.tiles().0, 0);

    // Zoomed in: the view, and a tile further each way, are rendered at that zoom.
    let centre = h.state().view.rect.center();
    h.state_mut().view.zoom_about(centre, 8.0);
    settle(&mut h, "the sharp tiles", |a| {
        a.view.sharp() && !a.view.tiles().1
    });
    let held = h.state().view.tiles().0;
    assert!(held >= 4, "{held}");

    // Panning shows what is already there: sharp on the very next frame, nothing rendered again.
    for _ in 0..10 {
        h.state_mut().view.offset += egui::vec2(-45.0, -30.0);
        h.run_steps(1);
        assert!(h.state().view.sharp());
    }
    settle(&mut h, "the tiles ahead", |a| !a.view.tiles().1);
    assert!(h.state().view.tiles().0 >= held);

    // A dark sheet is drawn again, and comes back sharp.
    h.state_mut().set_dark(true);
    h.run_steps(1);
    assert!(!h.state().view.sharp());
    settle(&mut h, "the dark tiles", |a| a.view.sharp());

    // Zoomed back out, the tiles are let go.
    h.state_mut().view.fit();
    settle(&mut h, "the fitted sheet", |a| a.view.tiles().0 == 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tags_are_found_and_counted_from_one_button() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui-tags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("set.pdf");
    std::fs::write(&pdf, lettered(false)).unwrap();
    let file = pdf.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[file]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    // The button offers the tags written on the sheet: not the sheet number, not the scale.
    h.get_by_label("Find tags…").click();
    h.run_steps(2);
    settle(&mut h, "the tags", |a| !a.tagging());
    let offered: Vec<(String, usize)> = match &h.state().dialog {
        Some(Dialog::Tags { list }) => list.iter().map(|t| (t.text.clone(), t.count)).collect(),
        _ => panic!("no tags offered: {}", h.state().status),
    };
    assert_eq!(
        offered,
        vec![("LP-1".to_string(), 2), ("LP-12".to_string(), 1)]
    );
    shot(&mut h, "tags-1-offered");
    // Adding them counts each on every sheet, as one step that Undo takes back.
    h.get_by_label("Add 2 as counts").click();
    h.run_steps(2);
    settle(&mut h, "the counts", |a| !a.busy());
    assert!(h.state().dialog.is_none());
    let totals: Vec<(String, usize)> = h
        .state()
        .job
        .items
        .iter()
        .map(|i| (i.name.clone(), h.state().job.summary().count_total(i.id)))
        .collect();
    assert_eq!(totals, offered);
    shot(&mut h, "tags-2-counted");
    // What is counted already is not offered again.
    h.state_mut().find_tags();
    settle(&mut h, "the tags again", |a| !a.tagging());
    assert!(h.state().dialog.is_none(), "{}", h.state().status);
    assert!(h.state().status.starts_with("No tags found"));
    h.state_mut().undo();
    settle(&mut h, "the undo", |a| !a.busy());
    assert!(h.state().job.items.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn polygons_regions_text_and_revisions() {
    let dir = std::env::temp_dir().join(format!("takeoff-ui2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("set.pdf");
    std::fs::write(&pdf, lettered(false)).unwrap();
    let revised = dir.join("set-rev1.pdf");
    std::fs::write(&revised, lettered(true)).unwrap();

    let file = pdf.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[file]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    let sheet = h.state().current.unwrap();

    // The scale written on the sheet is offered, one click away. 72 points are then 10 ft.
    assert_eq!(h.state().page().unwrap().scales, vec!["1\" = 10'"]);
    h.get_by_label("Use 1\" = 10'").click();
    h.run_steps(3);
    let real = h.state().job.real(sheet, 72.0).unwrap();
    assert!((real - 10.0).abs() < 1e-9, "{real}");

    // The sheet number in the title block is offered as the sheet's name.
    assert_eq!(h.state().job.sheet(sheet).unwrap().name, "set");
    h.get_by_label("Name from title blocks").click();
    settle(&mut h, "the title blocks", |a| !a.naming());
    match &h.state().dialog {
        Some(Dialog::Names { list }) => assert_eq!(list[0].new, "E-101"),
        _ => panic!("sheet names should be offered: {}", h.state().status),
    }
    h.run_steps(2);
    shot(&mut h, "20-names");
    h.get_by_label("Rename 1").click();
    h.run_steps(3);
    assert_eq!(h.state().job.sheet(sheet).unwrap().name, "E-101");

    // A polygon: four corners, closed by clicking the first again. 80 by 80 points is
    // 11.11 ft square.
    h.get_by_label("Measure: line ⏷").click();
    h.run_steps(3);
    h.get_by_label("Area ⏵").click();
    h.run_steps(3);
    h.get_by_label("Polygon").click();
    h.run_steps(3);
    assert_eq!(h.state().mode, Mode::Area(ShapeKind::Polygon));
    for p in [
        [280.0, 120.0],
        [360.0, 120.0],
        [360.0, 200.0],
        [280.0, 200.0],
    ] {
        click(&mut h, p);
    }
    assert_eq!(h.state().measure.len(), 4);
    shot(&mut h, "21-polygon");
    click(&mut h, [280.0, 120.0]);
    assert!(h.state().measure.is_empty(), "{}", h.state().status);
    let area = h.state().active.unwrap();
    assert_eq!(h.state().job.item(area).unwrap().what(), Kind::Area);
    let total = h.state().job.summary().area_total(area).0;
    assert!((total - 123.46).abs() < 0.3, "{total} {}", h.state().status);
    let around = h.state().job.summary().perimeter_total(area);
    assert!((around - 44.44).abs() < 0.2, "{around}");
    // Enter finishes a polygon too; two corners are not enough.
    click(&mut h, [20.0, 20.0]);
    click(&mut h, [40.0, 20.0]);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().measure.len(), 2, "{}", h.state().status);
    click(&mut h, [40.0, 40.0]);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().job.item(area).unwrap().shapes().unwrap().len(), 2);
    h.state_mut().undo();

    // A cut-out drawn inside it comes off: 40 by 40 points is 30.86 sq ft.
    h.state_mut().set_mode(Mode::Cutout(ShapeKind::Rectangle));
    click(&mut h, [300.0, 140.0]);
    click(&mut h, [340.0, 180.0]);
    let total = h.state().job.summary().area_total(area).0;
    assert!((total - 92.6).abs() < 0.3, "{total} {}", h.state().status);
    // Outside any area there is nothing to cut out of.
    click(&mut h, [20.0, 20.0]);
    click(&mut h, [40.0, 40.0]);
    assert!(
        h.state().status.contains("inside an area"),
        "{}",
        h.state().status
    );
    shot(&mut h, "22-cutout");

    // Text is counted like a symbol: the two LP-1 tags, not LP-12.
    h.get_by_label("Count text…").click();
    h.run_steps(3);
    h.event(egui::Event::Text("LP-1".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.is_none(), "{}", h.state().status);
    settle(&mut h, "the text count", |a| !a.busy());
    let tags = h.state().active.unwrap();
    assert_eq!(h.state().job.item(tags).unwrap().name, "LP-1");
    assert_eq!(h.state().job.summary().count_total(tags), 2);

    // A change made in the details panel is one undo step.
    assert!(
        h.state()
            .job
            .item(tags)
            .unwrap()
            .count()
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .whole_word
    );
    h.get_by_label("Whole tags only").click();
    h.run_steps(3);
    let whole = |a: &App| {
        a.job
            .item(tags)
            .unwrap()
            .count()
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .whole_word
    };
    assert!(!whole(h.state()));
    h.state_mut().undo();
    assert!(whole(h.state()), "the tick is undone");
    assert_eq!(h.state().job.summary().count_total(tags), 2);

    // Keys choose tools, but not while something is half drawn.
    for (key, tool) in [
        (egui::Key::P, Tool::Symbol),
        (egui::Key::C, Tool::Count),
        (egui::Key::T, Tool::Trace),
        (egui::Key::K, Tool::Calibrate),
        (egui::Key::R, Tool::Region),
        (egui::Key::V, Tool::Select),
    ] {
        h.key_press(key);
        h.run_steps(2);
        assert_eq!(h.state().tool, tool);
    }
    h.key_press(egui::Key::A);
    h.run_steps(2);
    assert_eq!(h.state().mode, Mode::Area(ShapeKind::Rectangle));
    h.key_press(egui::Key::L);
    h.run_steps(2);
    assert_eq!(
        (h.state().tool, h.state().mode),
        (Tool::Measure, Mode::Line)
    );
    click(&mut h, [20.0, 20.0]);
    h.key_press(egui::Key::V);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Measure, "a half-drawn run is kept");
    assert_eq!(h.state().measure.len(), 1);
    // The toolbar doesn't throw it away either.
    h.get_by_label("Select").click();
    h.run_steps(2);
    h.get_by_label("Trace run").click();
    h.run_steps(2);
    assert_eq!(
        (h.state().tool, h.state().measure.len()),
        (Tool::Measure, 1)
    );
    assert!(h.state().status.contains("Esc"), "{}", h.state().status);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press(egui::Key::V);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Select);
    let zoom = h.state().view.zoom;
    h.key_press(egui::Key::Plus);
    h.run_steps(2);
    assert!(h.state().view.zoom > zoom);
    h.key_press(egui::Key::F);
    h.run_steps(2);
    assert!((h.state().view.zoom - zoom).abs() < 1e-3);
    h.key_press(egui::Key::D);
    h.run_steps(2);
    assert!(h.state().dark);
    h.key_press(egui::Key::D);
    h.run_steps(2);
    settle(&mut h, "the light sheet", |a| a.view.rendered());
    h.state_mut().active = Some(tags);

    // A symbol, counted three times.
    h.state_mut().pick_symbol([47.0, 87.0, 63.0, 111.0]);
    settle(&mut h, "the count", |a| !a.busy());
    h.state_mut().rename = None;
    let boxes = h.state().active.unwrap();
    assert_eq!(h.state().job.summary().count_total(boxes), 3);

    // A "don't count here" box around the first one takes it out of the count.
    h.get_by_label("Regions ⏷").click();
    h.run_steps(3);
    h.get_by_label("Don't count here").click();
    h.run_steps(3);
    assert_eq!(h.state().tool, Tool::Region);
    drag(&mut h, [40.0, 80.0], [72.0, 116.0]);
    assert_eq!(h.state().job.regions.len(), 1, "{}", h.state().status);
    assert_eq!(h.state().job.summary().count_total(boxes), 2);
    shot(&mut h, "23-region");
    // Select the region and delete it: the symbol is counted again.
    h.state_mut().set_tool(Tool::Select);
    click(&mut h, [42.0, 82.0]);
    assert!(h.state().selected_region.is_some(), "{}", h.state().status);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(h.state().job.summary().count_total(boxes), 3);

    // A zone around the third symbol: its name is asked for, and the count is broken down.
    h.state_mut().set_region(RegionDraw::Zone);
    drag(&mut h, [240.0, 60.0], [272.0, 96.0]);
    assert!(matches!(h.state().dialog, Some(Dialog::Zone { .. })));
    h.run_steps(2);
    h.event(egui::Event::Text("Plant room".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.is_none(), "{}", h.state().status);
    let zones: Vec<(String, f64)> = h
        .state()
        .job
        .summary()
        .zones
        .iter()
        .filter(|z| z.item == boxes)
        .map(|z| (z.zone.clone(), z.quantity))
        .collect();
    assert_eq!(
        zones,
        vec![("Plant room".to_string(), 1.0), (String::new(), 2.0)]
    );
    h.state_mut().active = Some(boxes);
    h.run_steps(3);
    h.get_by_label("By zone");
    shot(&mut h, "24-zones");

    // A run with extras shows its length to order.
    h.state_mut().set_mode(Mode::Line);
    click(&mut h, [20.0, 280.0]);
    click(&mut h, [92.0, 280.0]);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let wire = h.state().active.unwrap();
    assert_eq!(h.state().job.item(wire).unwrap().what(), Kind::Length);
    if let takeoff::job::ItemKind::Length(l) = &mut h.state_mut().job.item_mut(wire).unwrap().kind {
        l.multiplier = 3.0;
    }
    h.state_mut().job_changed();
    h.run_steps(3);
    h.get_by_label("Length to order");
    let order = h.state().job.summary().order_total(wire);
    assert!((order - 30.0).abs() < 0.2, "{order}");

    // Tracing the same run twice (a double-click does) measures it once.
    let runs = |a: &App| a.job.item(wire).unwrap().length().unwrap().runs.len();
    let before = runs(h.state());
    h.state_mut().trace_at([100.0, 240.0], 3.0);
    h.state_mut().trace_at([100.0, 240.0], 3.0);
    assert_eq!(runs(h.state()), before + 1);
    assert!(
        h.state().status.contains("already measured"),
        "{}",
        h.state().status
    );
    h.state_mut().undo();
    assert_eq!(runs(h.state()), before);

    // The marked-up PDFs are written beside nothing they could overwrite.
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    h.state_mut().export_marked(&out);
    assert!(
        out.join("set-takeoff.pdf").is_file(),
        "{}",
        h.state().status
    );
    if let Some(shots) = std::env::var_os("TAKEOFF_SHOTS") {
        std::fs::copy(
            out.join("set-takeoff.pdf"),
            PathBuf::from(shots).join("marked.pdf"),
        )
        .unwrap();
    }
    assert_eq!(std::fs::read(&pdf).unwrap(), lettered(false));

    // The revision replaces the sheet: the takeoff stays, symbols are counted again (the
    // third is gone), and what changed is shown.
    h.state_mut().set_tool(Tool::Select);
    h.state_mut().ask_revision(sheet, revised.clone());
    assert!(matches!(
        h.state().dialog,
        Some(Dialog::Revise { pages: 1, .. })
    ));
    h.run_steps(3);
    shot(&mut h, "25-revise");
    h.get_by_label("Replace").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none(), "{}", h.state().status);
    settle(&mut h, "the revision", |a| {
        !a.busy() && a.page().is_some() && a.changes().is_some() && a.view.rendered()
    });
    assert!(h.state().revised());
    assert_eq!(h.state().job.summary().count_total(boxes), 2);
    assert_eq!(h.state().job.summary().count_total(tags), 2);
    let total = h.state().job.summary().area_total(area).0;
    assert!((total - 92.6).abs() < 0.3, "the area is kept: {total}");
    let diff = h.state().changes().unwrap();
    assert_eq!((diff.added.len(), diff.removed.len()), (1, 6));
    assert_eq!(diff.boxes.len(), 2);
    h.run_steps(3);
    shot(&mut h, "26-changes");
    h.get_by_label("Show changes");

    // Undo shows the earlier drawing again, with its count; redo the revision.
    h.state_mut().undo();
    settle(&mut h, "the earlier drawing", |a| {
        !a.busy() && a.page().is_some()
    });
    assert!(!h.state().revised() && h.state().changes().is_none());
    assert_eq!(h.state().job.sheet(sheet).unwrap().file, pdf);
    assert_eq!(h.state().page().unwrap().page.segments.len(), 20);
    h.state_mut().redo();
    settle(&mut h, "the revision again", |a| {
        !a.busy() && a.page().is_some() && a.changes().is_some()
    });
    assert_eq!(h.state().page().unwrap().page.segments.len(), 15);

    // Save and reopen: zones, regions, the cut-out and the revision come back.
    let job = dir.join("takeoff.json");
    assert!(h.state_mut().save_job(&job));
    let saved = h.state().job.clone();
    h.state_mut().open_job(&job);
    assert_eq!(h.state().job, saved);

    // A sheet can be put back to the earlier drawing the same way.
    h.state_mut().revise(sheet, &pdf, 0, false);
    settle(&mut h, "the earlier drawing", |a| {
        !a.busy() && a.page().is_some()
    });
    assert_eq!(h.state().job.sheet(sheet).unwrap().file, pdf);
    assert_eq!(h.state().job.summary().count_total(boxes), 3);

    // Drawings added later are searched for what is already being counted.
    let more = dir.join("more.pdf");
    std::fs::write(&more, lettered(false)).unwrap();
    h.state_mut().add_files(std::slice::from_ref(&more));
    settle(&mut h, "the counts on the new sheet", |a| !a.busy());
    assert_eq!(h.state().job.sheets.len(), 2);
    assert_eq!(h.state().job.summary().count_total(boxes), 6);
    assert_eq!(h.state().job.summary().count_total(tags), 4);

    // A sheet that can't be searched is said to be missing from the count, not passed over.
    std::fs::remove_file(&more).unwrap();
    h.state_mut().start_count(boxes);
    settle(&mut h, "the recount", |a| !a.busy());
    assert!(
        h.state().status.contains("1 sheet could not be searched"),
        "{}",
        h.state().status
    );

    // Find symbols says so too, and still offers what it found on the sheets it could read.
    h.state_mut().find_symbols();
    settle(&mut h, "the symbol search", |a| !a.finding());
    assert!(
        h.state().status.contains("NOT searched"),
        "{}",
        h.state().status
    );
    assert!(matches!(h.state().dialog, Some(Dialog::Found { .. })));
    h.state_mut().dialog = None;
    h.run_steps(2);

    // Opening another takeoff over unsaved work asks first; once opened, it is not marked as
    // changed and there is nothing to undo back to.
    assert!(h.state().dirty);
    h.state_mut().request_open(&job);
    assert!(matches!(h.state().dialog, Some(Dialog::ConfirmOpen { .. })));
    h.run_steps(3);
    h.get_by_label("Open without saving").click();
    h.run_steps(4);
    assert_eq!(h.state().job, saved);
    assert!(
        !h.state().dirty && !h.state().can_undo(),
        "{}",
        h.state().status
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A look at a real drawing set: `TAKEOFF_SAMPLE=<pdf> TAKEOFF_REGION=page,x0,y0,x1,y1
/// TAKEOFF_SHOTS=<dir> [TAKEOFF_DARK=1] [TAKEOFF_FIND=1]`. Does nothing when they are not set (drawings are never in the repo).
#[test]
fn a_real_drawing() {
    let (Some(sample), Some(region)) = (
        std::env::var_os("TAKEOFF_SAMPLE"),
        std::env::var("TAKEOFF_REGION").ok(),
    ) else {
        return;
    };
    let n: Vec<f64> = region
        .split(',')
        .map(|v| v.trim().parse().expect("a number"))
        .collect();
    let file = PathBuf::from(sample);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[file]);
            app
        });
    settle(&mut h, "the first sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    // `TAKEOFF_DARK=1` looks at it as a dark sheet.
    h.state_mut()
        .set_dark(std::env::var_os("TAKEOFF_DARK").is_some());
    let sheet = h.state().job.sheets[n[0] as usize].id;
    h.state_mut().show_sheet(sheet);
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    h.state_mut().set_tool(Tool::Symbol);
    h.state_mut().pick_symbol([n[1], n[2], n[3], n[4]]);
    settle(&mut h, "the count", |a| !a.busy());
    let item = h.state().active.unwrap();
    println!("{}", h.state().status);
    println!("{}", h.state().job.csv());
    shot(&mut h, "real-1-counted");
    // Zoom in on the picked symbol: the visible part is redrawn sharply and marks stay aligned.
    let centre = screen(&h, [(n[1] + n[3]) / 2.0, (n[2] + n[4]) / 2.0]);
    h.state_mut().view.zoom_about(centre, 5.0);
    settle(&mut h, "the sharp view", |a| a.view.sharp());
    shot(&mut h, "real-2-zoomed");
    for other in h
        .state()
        .job
        .sheets
        .iter()
        .map(|s| s.id)
        .filter(|s| *s != sheet)
        .collect::<Vec<_>>()
    {
        h.state_mut().show_sheet(other);
        settle(&mut h, "another sheet", |a| {
            a.page().is_some() && a.view.rendered()
        });
        shot(&mut h, &format!("real-sheet-{other}"));
    }
    assert!(h.state().job.summary().count_total(item) > 0);
    // `TAKEOFF_FIND=1` also looks at what the symbol finder offers.
    if std::env::var_os("TAKEOFF_FIND").is_some() {
        h.state_mut().find_symbols();
        settle(&mut h, "the symbol search", |a| !a.finding());
        println!("{}", h.state().status);
        shot(&mut h, "real-found");
    }
}

/// The takeoff list: filtered by name, kind and sheet, laid out under headings, and shown in a
/// window of its own.
#[test]
fn the_takeoff_list_is_filtered_grouped_and_popped_out() {
    use estimate_app::GroupBy;
    let dir = std::env::temp_dir().join(format!("takeoff-list-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (one, two) = (dir.join("E-101.pdf"), dir.join("E-102.pdf"));
    std::fs::write(&one, drawing()).unwrap();
    // A second sheet with one copy of the symbol and a line of its own.
    std::fs::write(
        &two,
        pdf_bytes(
            "",
            &format!("{}0.5 w 40 60 m 200 60 l S", symbol_at(80.0, 150.0)),
        ),
    )
    .unwrap();
    let files = vec![one, two];
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&files);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    let (first, second) = (h.state().job.sheets[0].id, h.state().job.sheets[1].id);

    // A symbol counted on both sheets, a hand count on the first, a run on the second.
    h.state_mut().set_tool(Tool::Symbol);
    h.state_mut().pick_symbol([48.0, 88.0, 62.0, 110.0]);
    settle(&mut h, "the count", |a| !a.busy());
    h.state_mut().rename = None;
    let symbol = h.state().active.unwrap();
    let app = h.state_mut();
    app.job.rename_item(symbol, "Receptacle").unwrap();
    app.job.set_item_group(symbol, "Power").unwrap();
    let boxes = app.job.add_count("Junction box");
    app.job.toggle_mark(boxes, first, [300.0, 200.0]).unwrap();
    app.job.set_item_group(boxes, "Power").unwrap();
    let emt = app.job.add_length("3/4 in EMT");
    app.job
        .add_run(
            emt,
            second,
            vec![vec![[40.0, 240.0], [200.0, 240.0]]],
            false,
        )
        .unwrap();
    app.job.set_item_group(emt, "Conduit").unwrap();
    let spare = app.job.add_count("Spare");
    h.run_steps(3);
    for name in ["Receptacle", "Junction box", "3/4 in EMT", "Spare"] {
        h.get_by_label(name);
    }
    shot(&mut h, "list-1-plain");

    // By name or group.
    h.state_mut().list.filter = "junc".into();
    h.run_steps(3);
    h.get_by_label("Junction box");
    assert!(h.query_by_label("Receptacle").is_none());
    h.get_by_label("1 of 4 items listed");
    h.state_mut().list.filter = "power".into();
    h.run_steps(3);
    h.get_by_label("Receptacle");
    h.get_by_label("Junction box");
    assert!(h.query_by_label("3/4 in EMT").is_none());
    // By kind, and what is on the sheet on screen (the first: the run is on the second).
    h.state_mut().list.filter.clear();
    h.state_mut().list.kind = Some(Kind::Length);
    h.run_steps(3);
    h.get_by_label("3/4 in EMT");
    assert!(h.query_by_label("Spare").is_none());
    h.state_mut().list.on_sheet = true;
    h.run_steps(3);
    h.get_by_label("No item matches the filter.");
    h.get_by_label("Clear").click();
    h.run_steps(3);
    assert!(!h.state().list.filtering());
    h.get_by_label("Spare");

    // Under the groups the items were put in, each heading with its count.
    h.state_mut().list.group_by = GroupBy::Group;
    h.run_steps(3);
    for heading in ["Power", "Conduit", "No group"] {
        h.get_by_label(heading);
    }
    h.get_by_label("5 ea");
    shot(&mut h, "list-2-groups");
    h.state_mut().list.group_by = GroupBy::Kind;
    h.run_steps(3);
    h.get_by_label("Counts");
    h.get_by_label("Lengths");
    assert!(h.query_by_label("Areas").is_none());
    // By sheet an item is listed on every sheet it is on, with what is on that sheet.
    h.state_mut().list.group_by = GroupBy::Sheet;
    h.run_steps(3);
    h.get_by_label("Not on any sheet");
    assert_eq!(h.query_all_by_label("Receptacle").count(), 2);
    h.get_by_label("3 ea");
    shot(&mut h, "list-3-sheets");

    // A group typed in the item's details moves it there.
    h.state_mut().list.group_by = GroupBy::Group;
    h.state_mut().active = Some(spare);
    h.run_steps(3);
    let before = h.state().job.clone();
    h.state_mut().job.set_item_group(spare, "Spares").unwrap();
    h.state_mut().job_changed();
    h.run_steps(3);
    h.get_by_label("Spares");
    assert_ne!(h.state().job, before);

    // Popped out it is in a window of its own (here, where there is only one window, one
    // floating inside it), with everything still in it; Dock puts it back.
    h.get_by_label("Pop out").click();
    h.run_steps(4);
    assert!(h.state().list.popped);
    h.get_by_label("Receptacle");
    h.get_by_label("Spares");
    shot(&mut h, "list-4-popped");
    h.get_by_label("Dock").click();
    h.run_steps(4);
    assert!(!h.state().list.popped);
    h.get_by_label("Pop out");

    // The groups, and how the list is filtered and grouped, are kept with the takeoff. They
    // are not edits: filtering makes no undo step and leaves a saved takeoff saved.
    h.state_mut().list.filter = "rec".into();
    h.state_mut().list.kind = Some(Kind::Count);
    h.run_steps(3);
    let saved = dir.join("takeoff.json");
    assert!(h.state_mut().save_job(&saved));
    assert!(!h.state().dirty);
    let reopened = takeoff::job::Job::load(&saved).unwrap();
    assert_eq!(reopened.group_names(), ["Power", "Conduit", "Spares"]);
    assert_eq!(reopened.list.filter, "rec");
    assert_eq!(reopened.list.group_by, GroupBy::Group);

    // Changed on screen, then the takeoff opened again: the list is as it was saved.
    let app = h.state_mut();
    app.list.filter.clear();
    app.list.kind = None;
    app.list.on_sheet = true;
    app.list.group_by = GroupBy::Sheet;
    h.run_steps(3);
    assert!(!h.state().dirty, "filtering is not an edit");
    h.state_mut().open_job(&saved);
    h.run_steps(3);
    let list = &h.state().list;
    assert_eq!(list.filter, "rec");
    assert_eq!(list.kind, Some(Kind::Count));
    assert!(!list.on_sheet);
    assert_eq!(list.group_by, GroupBy::Group);
    h.get_by_label("Receptacle");
    assert!(h.query_by_label("Junction box").is_none());
    h.get_by_label("Power");

    // A takeoff saved without a layout opens with the plain list.
    h.state_mut().list = Default::default();
    let plain = dir.join("plain.json");
    assert!(h.state_mut().save_job(&plain));
    h.state_mut().list.group_by = GroupBy::Kind;
    h.state_mut().open_job(&plain);
    assert_eq!(h.state().list.group_by, GroupBy::Nothing);

    // The CSV has the group as its first column, since items are in groups.
    let csv = dir.join("quantities.csv");
    h.state_mut().export_csv(&csv);
    let text = std::fs::read_to_string(&csv).unwrap();
    assert!(text.starts_with("group,item,type,"), "{text}");
    assert!(
        text.contains("\nPower,Receptacle,count,TOTAL,4,ea"),
        "{text}"
    );
}

/// Toolbars are dragged by their dots to another edge or beside another, put away and
/// brought back, and locked.
#[test]
fn toolbars_are_moved_and_put_away() {
    use estimate_app::bars::{Bar, Bars, Edge};
    let dir = std::env::temp_dir().join(format!("takeoff-ui-bars-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("E-101.pdf");
    std::fs::write(&pdf, drawing()).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[pdf]);
            app
        });
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    let pull = |h: &mut Harness<'static, App>, grip: &str, to: egui::Pos2, name: Option<&str>| {
        let from = h.get_by_label(grip).rect().center();
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + (to - from) * 0.5);
        h.run_steps(2);
        h.hover_at(to);
        h.run_steps(2);
        if let Some(name) = name {
            shot(h, name);
        }
        h.drop_at(to);
        h.run_steps(3);
    };
    let sheet = h.state().bar_move.sheet.expect("the sheet is shown");

    // The tools down the left of the sheet.
    pull(
        &mut h,
        "Move the Tools toolbar",
        sheet.left_center() + egui::vec2(30.0, 0.0),
        Some("toolbars-moving"),
    );
    assert_eq!(h.state().bars.edge(Bar::Tools), Edge::Left);
    assert_eq!(h.state().bars.rows(Edge::Top).len(), 2);
    let select = h.get_by_label("Select").rect();
    let count = h.get_by_label("Add / remove").rect();
    assert!(count.top() >= select.bottom(), "they run down the side");
    assert!(h.state().bar_move.sheet.unwrap().left() > sheet.left());
    h.get_by_label("Add / remove").click();
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::Count);
    shot(&mut h, "toolbars-left");

    // The scale before the File buttons, in their row.
    let file = h.get_by_label("Move the File toolbar").rect().center();
    pull(&mut h, "Move the Scale toolbar", file, None);
    assert_eq!(
        h.state().bars.rows(Edge::Top),
        vec![vec![Bar::Scale, Bar::File, Bar::Edit, Bar::View]]
    );
    // Along the bottom, above the status line.
    let bottom = h.state().bar_move.sheet.unwrap().center_bottom() - egui::vec2(0.0, 20.0);
    pull(&mut h, "Move the Undo and redo toolbar", bottom, None);
    assert_eq!(h.state().bars.edge(Bar::Edit), Edge::Bottom);
    h.get_by_label("Undo");
    shot(&mut h, "toolbars-moved");

    // Put away from the menu on its dots, and brought back in Settings.
    h.get_by_label("Move the Undo and redo toolbar")
        .click_secondary();
    h.run_steps(3);
    h.get_by_label("Put away").click();
    h.run_steps(3);
    assert!(!h.state().bars.shown(Bar::Edit));
    assert!(h.query_by_label("Undo").is_none());
    h.get_by_label("Settings").click();
    h.run_steps(3);
    h.get_by_label("Toolbars").click();
    h.run_steps(5);
    shot(&mut h, "toolbars-settings");
    h.get_by_label("Undo and redo").click();
    h.run_steps(3);
    assert!(h.state().bars.shown(Bar::Edit));
    assert!(h.query_all_by_label("Undo").next().is_some());

    // Locked, there is nothing to drag them by.
    h.get_by_label("Lock toolbars").click();
    h.run_steps(3);
    assert!(h.query_by_label("Move the Tools toolbar").is_none());
    h.get_by_label("Usual toolbars").click();
    h.run_steps(3);
    assert_eq!(h.state().bars, Bars::default());
    std::fs::remove_dir_all(&dir).ok();
}
