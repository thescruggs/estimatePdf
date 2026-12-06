//! Drives the real window (headless): pick a symbol, correct the count by hand, calibrate the
//! scale and measure a run. Set `TAKEOFF_SHOTS=<dir>` to save screenshots along the way.

use std::path::PathBuf;

use egui_kittest::Harness;
use estimate_app::{App, Dialog, Named, Scope, Tool};

/// One 400×300 page: three copies of a symbol (a box with a diagonal and a tail), an L-shaped
/// run, and a 72-point dimension line.
fn drawing() -> Vec<u8> {
    let symbol = "0 0 10 10 re S 0 0 m 10 10 l S 5 0 m 5 -8 l S";
    let at = |x: f64, y: f64| format!("q 1 0 0 1 {x} {y} cm {symbol} Q\n");
    let content = format!(
        "{}{}{}0.5 w 40 60 m 240 60 l 240 150 l S 300 40 m 372 40 l S",
        at(50.0, 200.0),
        at(150.0, 200.0),
        at(250.0, 220.0)
    );
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Resources << >> /Contents 4 0 R >>"
            .to_string(),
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
    h.state_mut().open_job(&job);
    assert_eq!(h.state().job, saved);
    assert_eq!(h.state().current, Some(sheet));
    std::fs::remove_dir_all(&dir).ok();
}

/// A look at a real drawing set: `TAKEOFF_SAMPLE=<pdf> TAKEOFF_REGION=page,x0,y0,x1,y1
/// TAKEOFF_SHOTS=<dir> [TAKEOFF_DARK=1]`. Does nothing when they are not set (drawings are never in the repo).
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
}
