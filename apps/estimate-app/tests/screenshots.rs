//! Makes the README's screenshots from a drawing built here (no real drawing is ever used):
//! `TAKEOFF_README_SHOTS=docs/images cargo test -p estimate-app --test screenshots`.
//! Does nothing when the variable is not set.

use std::path::{Path, PathBuf};

use egui_kittest::Harness;
use estimate_app::{App, Dialog, Mode, RegionDraw, ShapeKind, Tool, ZoneTarget};
use takeoff::job::{ItemKind, Kind};

const W: f64 = 792.0;
const H: f64 = 612.0;

/// A circle of radius `r` as four Bézier quarters.
fn circle(x: f64, y: f64, r: f64) -> String {
    let k = r * 0.5523;
    format!(
        "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c S\n",
        x + r,
        y,
        x + r,
        y + k,
        x + k,
        y + r,
        x,
        y + r,
        x - k,
        y + r,
        x - r,
        y + k,
        x - r,
        y,
        x - r,
        y - k,
        x - k,
        y - r,
        x,
        y - r,
        x + k,
        y - r,
        x + r,
        y - k,
        x + r,
        y,
    )
}

/// A duplex receptacle: a circle with two bars.
fn receptacle(x: f64, y: f64) -> String {
    format!(
        "{}{} {} m {} {} l S {} {} m {} {} l S\n",
        circle(x, y, 6.0),
        x - 2.5,
        y - 6.0,
        x - 2.5,
        y + 6.0,
        x + 2.5,
        y - 6.0,
        x + 2.5,
        y + 6.0,
    )
}

/// A light fixture: a square with a cross.
fn light(x: f64, y: f64) -> String {
    let (a, b, c, d) = (x - 7.0, y - 7.0, x + 7.0, y + 7.0);
    format!("{a} {b} 14 14 re S {a} {b} m {c} {d} l S {a} {d} m {c} {b} l S\n")
}

fn text(x: f64, y: f64, size: f64, s: &str) -> String {
    format!("BT /F1 {size} Tf 1 0 0 -1 {x} {y} Tm ({s}) Tj ET\n")
}

/// A small power plan, drawn with y down from the top of the sheet. The revision moves a
/// receptacle, adds a light and a partition.
fn plan(revision: bool) -> Vec<u8> {
    let mut c = format!("1 0 0 -1 0 {H} cm\n0 0 0 RG 0 0 0 rg\n");
    // Sheet border and title block.
    c += "1.5 w 18 18 756 576 re S 594 522 180 72 re S 594 548 m 774 548 l S\n";
    c += &text(602.0, 538.0, 9.0, "POWER PLAN - LEVEL 1");
    c += &text(602.0, 564.0, 7.0, "SCALE: 1/8\" = 1'-0\"");
    c += &text(602.0, 584.0, 7.0, if revision { "REV 1" } else { "REV 0" });
    c += &text(700.0, 586.0, 20.0, "E-101");
    // Walls.
    c += "2.2 w 90 80 560 360 re S 370 80 m 370 300 l 650 300 l S 90 340 m 190 340 l 190 440 l S\n";
    if revision {
        c += "230 300 m 370 300 l S\n";
    }
    c += "0.7 w\n";
    for (x, y, s) in [
        (190.0, 230.0, "OFFICE"),
        (470.0, 205.0, "CONFERENCE"),
        (118.0, 362.0, "ELEC"),
        (400.0, 352.0, "OPEN OFFICE"),
    ] {
        c += &text(x, y, 8.0, s);
    }
    // Receptacles along the walls.
    let mut receptacles = vec![
        (120.0, 92.0),
        (240.0, 92.0),
        (340.0, 92.0),
        (400.0, 92.0),
        (520.0, 92.0),
        (260.0, 428.0),
        (400.0, 428.0),
        (560.0, 428.0),
        (638.0, 370.0),
    ];
    receptacles.push(if revision {
        (638.0, 180.0)
    } else {
        (620.0, 92.0)
    });
    for (x, y) in &receptacles {
        c += &receptacle(*x, *y);
    }
    let mut lights = vec![
        (170.0, 170.0),
        (290.0, 170.0),
        (230.0, 262.0),
        (450.0, 380.0),
        (570.0, 380.0),
        (450.0, 150.0),
        (570.0, 150.0),
        (510.0, 250.0),
    ];
    if revision {
        lights.push((300.0, 370.0));
    }
    for (x, y) in &lights {
        c += &light(*x, *y);
    }
    // Panels and their tags.
    c += "100 372 10 34 re S 632 252 10 34 re S\n";
    c += &text(114.0, 392.0, 7.0, "LP-1");
    c += &text(600.0, 292.0, 7.0, "LP-2");
    c += &text(200.0, 122.0, 6.0, "LP-1");
    c += &text(330.0, 404.0, 6.0, "LP-1");
    c += &text(450.0, 122.0, 6.0, "LP-2");
    // Conduit runs, with a stub towards each receptacle.
    c += "0.5 w 105 372 m 105 110 l 340 110 l S 120 110 m 120 100 l S 240 110 m 240 100 l S 340 110 m 340 100 l S\n";
    c += "110 389 m 220 389 l 220 410 l 560 410 l S 260 410 m 260 420 l S 400 410 m 400 420 l S 560 410 m 560 420 l S\n";
    if revision {
        c += "637 252 m 637 110 l 400 110 l S 400 110 m 400 100 l S 520 110 m 520 100 l S\n";
    } else {
        c += "637 252 m 637 110 l 400 110 l S 400 110 m 400 100 l S 520 110 m 520 100 l S 620 110 m 620 100 l S\n";
    }
    // The symbol legend.
    c += "0.7 w 30 470 190 110 re S\n";
    c += &text(38.0, 486.0, 8.0, "LEGEND");
    c += &receptacle(50.0, 508.0);
    c += &text(66.0, 511.0, 7.0, "DUPLEX RECEPTACLE");
    c += &light(50.0, 538.0);
    c += &text(66.0, 541.0, 7.0, "LIGHT FIXTURE");
    c += "45 556 10 16 re S\n";
    c += &text(66.0, 567.0, 7.0, "PANELBOARD");

    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> >> /Contents 4 0 R >>"
        ),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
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
    for _ in 0..600 {
        h.run_steps(2);
        if done(h.state()) {
            h.run_steps(3);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    panic!("timed out waiting for {what}: {}", h.state().status);
}

/// Save the window as `<name>.png`, and with the sheet dark as `<name>-dark.png`.
fn shots(h: &mut Harness<'static, App>, dir: &Path, name: &str, dark_too: bool) {
    let save = |h: &mut Harness<'static, App>, file: String| {
        settle(h, "the sheet", |a| a.view.rendered() && !a.busy());
        // No keyboard-focus ring left over from the steps that set the picture up.
        h.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        h.run_steps(8);
        std::thread::sleep(std::time::Duration::from_millis(250));
        settle(h, "the sharp sheet", |a| a.view.rendered());
        h.render()
            .expect("renders")
            .save(dir.join(file))
            .expect("saves");
    };
    save(h, format!("{name}.png"));
    if dark_too {
        h.state_mut().set_dark(true);
        save(h, format!("{name}-dark.png"));
        h.state_mut().set_dark(false);
        h.run_steps(2);
    }
}

fn name(h: &mut Harness<'static, App>, item: u64, name: &str) {
    h.state_mut().rename = None;
    h.state_mut().job.rename_item(item, name).unwrap();
    h.state_mut().job_changed();
}

#[test]
fn readme_screenshots() {
    let Some(out) = std::env::var_os("TAKEOFF_README_SHOTS") else {
        return;
    };
    let out = std::path::absolute(PathBuf::from(out)).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let dir = std::env::temp_dir().join(format!("takeoff-shots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("power-plan.pdf");
    std::fs::write(&pdf, plan(false)).unwrap();
    let revised = dir.join("power-plan-rev1.pdf");
    std::fs::write(&revised, plan(true)).unwrap();

    let file = pdf.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 820.0))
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
    h.state_mut().job.rename_sheet(sheet, "E-101").unwrap();
    h.state_mut().job_changed();
    assert!(
        h.state_mut()
            .set_scale("1/8\" = 1'-0\"", estimate_app::Scope::Sheet)
    );

    // Find symbols: the list it offers.
    h.state_mut().find_symbols();
    settle(&mut h, "the symbol search", |a| !a.finding());
    assert!(
        matches!(h.state().dialog, Some(Dialog::Found { .. })),
        "{}",
        h.state().status
    );
    shots(&mut h, &out, "find-symbols", false);
    h.state_mut().dialog = None;

    // Counting: a symbol picked, another, and a tag counted as text.
    h.state_mut().pick_symbol([112.0, 84.0, 128.0, 99.0]);
    settle(&mut h, "the count", |a| !a.busy());
    let receptacles = h.state().active.unwrap();
    name(&mut h, receptacles, "Duplex receptacle");
    h.state_mut().active = None;
    h.state_mut().pick_symbol([162.0, 162.0, 178.0, 178.0]);
    settle(&mut h, "the count", |a| !a.busy());
    let lights = h.state().active.unwrap();
    name(&mut h, lights, "Light fixture");
    assert!(h.state_mut().count_text("LP-1", true));
    settle(&mut h, "the text count", |a| !a.busy());
    let s = h.state().job.summary();
    assert_eq!((s.count_total(receptacles), s.count_total(lights)), (11, 9));
    h.state_mut().active = Some(receptacles);
    h.state_mut().set_tool(Tool::Count);
    shots(&mut h, &out, "count", true);

    // Regions: the legend is not counted, and the conference room is a zone.
    h.state_mut().region = RegionDraw::Exclude;
    h.state_mut().draw_region([26.0, 466.0, 224.0, 584.0]);
    assert!(h.state_mut().set_zone(ZoneTarget::Sheet(sheet), "Level 1"));
    assert!(
        h.state_mut()
            .set_zone(ZoneTarget::Rect([372.0, 82.0, 648.0, 298.0]), "Conference")
    );
    let s = h.state().job.summary();
    assert_eq!((s.count_total(receptacles), s.count_total(lights)), (10, 8));
    h.state_mut().active = Some(receptacles);
    h.state_mut().set_region(RegionDraw::Zone);
    shots(&mut h, &out, "zones", true);

    // Runs: traced from the drawing, with what turns them into a length to order.
    let emt = h.state_mut().new_item(Kind::Length).unwrap();
    name(&mut h, emt, "3/4 in EMT, 3 #12");
    h.state_mut().set_tool(Tool::Trace);
    for at in [[105.0, 200.0], [300.0, 410.0], [637.0, 200.0]] {
        h.state_mut().trace_at(at, 3.0);
    }
    if let ItemKind::Length(l) = &mut h.state_mut().job.item_mut(emt).unwrap().kind {
        assert_eq!(l.runs.len(), 3);
        l.multiplier = 3.0;
        l.waste = 10.0;
        l.drop = Some(takeoff::job::Depth {
            text: "8ft".into(),
            meters: 8.0 * 0.3048,
        });
        l.drop_for = Some(receptacles);
        l.runs[0].name = "Homerun to LP-1".into();
    }
    h.state_mut().job_changed();
    h.state_mut().active = Some(emt);
    shots(&mut h, &out, "measure", true);

    // Areas: a polygon with a cut-out, a rectangle, and a volume.
    let carpet = h.state_mut().new_item(Kind::Area).unwrap();
    name(&mut h, carpet, "Carpet");
    h.state_mut().set_mode(Mode::Area(ShapeKind::Polygon));
    h.state_mut().measure = vec![
        [190.0, 82.0],
        [368.0, 82.0],
        [368.0, 302.0],
        [648.0, 302.0],
        [648.0, 438.0],
        [192.0, 438.0],
        [192.0, 338.0],
        [92.0, 338.0],
        [92.0, 82.0],
    ];
    h.state_mut().finish_polygon();
    h.state_mut().set_mode(Mode::Cutout(ShapeKind::Rectangle));
    h.state_mut().finish_shape([300.0, 300.0], [340.0, 340.0]);
    h.state_mut().set_mode(Mode::Volume(ShapeKind::Rectangle));
    h.state_mut().finish_shape([372.0, 82.0], [648.0, 298.0]);
    let outline = match &h.state().dialog {
        Some(Dialog::Depth { outline, .. }) => outline.clone(),
        _ => panic!("{}", h.state().status),
    };
    h.state_mut().dialog = None;
    assert!(h.state_mut().add_shape(outline, Some("4in")));
    let topping = h.state().active.unwrap();
    name(&mut h, topping, "Topping slab");
    h.state_mut().active = Some(carpet);
    h.state_mut().set_mode(Mode::Area(ShapeKind::Polygon));
    // Runs and counts step back so the shapes can be seen.
    for item in [emt, receptacles, lights] {
        h.state_mut().set_hidden(item, true);
    }
    shots(&mut h, &out, "areas", true);
    for item in [emt, receptacles, lights] {
        h.state_mut().set_hidden(item, false);
    }

    // The marked-up copy, as another PDF program shows it.
    h.state_mut().set_tool(Tool::Select);
    h.state_mut().export_marked(&dir);
    let marked = dir.join("power-plan-takeoff.pdf");
    assert!(marked.is_file(), "{}", h.state().status);
    let drawn = std::process::Command::new("pdftoppm")
        .args(["-r", "110", "-png", "-singlefile"])
        .arg(&marked)
        .arg(out.join("marked-pdf"))
        .status();
    assert!(
        drawn.is_ok_and(|s| s.success()),
        "pdftoppm is needed for the marked-up PDF picture"
    );

    // The revision: what changed, over the takeoff that was kept.
    for item in [carpet, topping] {
        h.state_mut().set_hidden(item, true);
    }
    assert!(h.state_mut().revise(sheet, &revised, 0, false));
    settle(&mut h, "the revision", |a| {
        !a.busy() && a.page().is_some() && a.changes().is_some()
    });
    h.state_mut().active = Some(receptacles);
    shots(&mut h, &out, "revision", true);
    std::fs::remove_dir_all(&dir).ok();
}
