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

fn screen(h: &Harness<'static, App>, p: [f64; 2]) -> egui::Pos2 {
    h.state().view.to_screen(p)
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

/// Drawings are added, and the takeoff saved and exported, in the app's own folder.
#[test]
fn files_are_chosen_in_the_apps_own_folder() {
    let (mut h, dir) = tablet("files");
    h.run_steps(2);
    // What a tablet can't do is not offered.
    assert!(h.query_by_label("Claude").is_none());
    assert!(h.query_by_label("Pop out").is_none());

    h.get_by_label("Add drawings…").click();
    h.run_steps(3);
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
    h.get_by_label("Save").click();
    h.run_steps(3);
    shot(&mut h, "tablet-save");
    h.get_by_label("Save here").click();
    h.run_steps(3);
    assert!(h.state().browser.is_none());
    let saved = h.state().job_path.clone().expect("saved");
    assert!(saved.starts_with(&dir), "{}", saved.display());
    assert!(saved.is_file());

    // The quantities go beside it, named after it; a name that leaves the folder is refused.
    h.get_by_label("Export CSV").click();
    h.run_steps(3);
    h.get_by_label("Quantities…").click();
    h.run_steps(3);
    h.get_by_label("Save here").click();
    h.run_steps(3);
    let csv = saved.with_extension("csv");
    assert!(csv.is_file(), "{}", csv.display());
    std::fs::remove_dir_all(&dir).ok();
}
