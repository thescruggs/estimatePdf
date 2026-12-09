//! The takeoff drawn onto a copy of the drawings: every counted symbol boxed, every run and
//! area drawn in its item's colour, and a legend of the quantities on each sheet. This is the
//! backup that goes with a bid, and what someone else checks the takeoff against.
//!
//! The marks are added as page content on top of the original, which is left as it is. The
//! original files are never written to.

use std::path::{Path, PathBuf};

use pdfcraft_cos::{Dict, Object, SaveOptions, write_full};
use pdfcraft_fonts::{helvetica_width, win_ansi};

use crate::{
    Point, Rect, Result, TakeoffError,
    extract::display_matrix,
    job::{Item, ItemKind, Job, Kind, Outline, RegionKind, Sheet, Summary},
};

fn n(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn rgb(c: [u8; 3]) -> String {
    format!(
        "{} {} {}",
        n(f64::from(c[0]) / 255.0),
        n(f64::from(c[1]) / 255.0),
        n(f64::from(c[2]) / 255.0)
    )
}

/// A line of text, upright, in a space whose y axis points down.
fn text(out: &mut String, x: f64, y: f64, size: f64, s: &str) {
    // The content is built as text, so bytes outside ASCII (an accented name, a dash) are
    // written as octal escapes rather than raw.
    let mut shown = String::from("(");
    for b in win_ansi(s) {
        match b {
            b'(' | b')' | b'\\' => {
                shown.push('\\');
                shown.push(b as char);
            }
            0x20..=0x7e => shown.push(b as char),
            _ => shown.push_str(&format!("\\{b:03o}")),
        }
    }
    shown.push(')');
    out.push_str(&format!(
        "BT /PCHelv {} Tf 1 0 0 -1 {} {} Tm {shown} Tj ET\n",
        n(size),
        n(x),
        n(y),
    ));
}

/// The path of an outline (not painted).
fn path(out: &mut String, o: &Outline) {
    match o {
        Outline::Rect { rect } => out.push_str(&format!(
            "{} {} {} {} re\n",
            n(rect[0]),
            n(rect[1]),
            n(rect[2] - rect[0]),
            n(rect[3] - rect[1])
        )),
        Outline::Polygon { points } => {
            for (i, p) in points.iter().enumerate() {
                out.push_str(&format!(
                    "{} {} {}\n",
                    n(p[0]),
                    n(p[1]),
                    if i == 0 { "m" } else { "l" }
                ));
            }
            out.push_str("h\n");
        }
        Outline::Circle { center, radius } => {
            // Four Bézier quarters.
            let (x, y, r) = (center[0], center[1], *radius);
            let k = r * 0.552_284_75;
            out.push_str(&format!("{} {} m\n", n(x + r), n(y)));
            let arcs = [
                [x + r, y + k, x + k, y + r, x, y + r],
                [x - k, y + r, x - r, y + k, x - r, y],
                [x - r, y - k, x - k, y - r, x, y - r],
                [x + k, y - r, x + r, y - k, x + r, y],
            ];
            for a in arcs {
                let v: Vec<String> = a.iter().map(|v| n(*v)).collect();
                out.push_str(&format!("{} c\n", v.join(" ")));
            }
            out.push_str("h\n");
        }
    }
}

/// A revision cloud around a box, stroked: arcs about `step` wide bulging out of each edge.
fn cloud(out: &mut String, rect: Rect, step: f64) {
    // Clockwise with y down, so (dy, -dx) of each edge's direction points out of the box.
    let corners = [
        [rect[0], rect[1]],
        [rect[2], rect[1]],
        [rect[2], rect[3]],
        [rect[0], rect[3]],
    ];
    out.push_str(&format!("{} {} m\n", n(corners[0][0]), n(corners[0][1])));
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if length < 1e-6 {
            continue;
        }
        let d = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        let count = (length / step).round().clamp(1.0, 2000.0);
        let width = length / count;
        // Control points this far out make an arc that rises about 0.4 of its width.
        let lift = [d[1] * width * 0.55, -d[0] * width * 0.55];
        for i in 0..count as usize {
            let p = [
                a[0] + d[0] * width * i as f64,
                a[1] + d[1] * width * i as f64,
            ];
            let q = [p[0] + d[0] * width, p[1] + d[1] * width];
            out.push_str(&format!(
                "{} {} {} {} {} {} c\n",
                n(p[0] + lift[0]),
                n(p[1] + lift[1]),
                n(q[0] + lift[0]),
                n(q[1] + lift[1]),
                n(q[0]),
                n(q[1])
            ));
        }
    }
    out.push_str("h S\n");
}

/// An item's quantity on one sheet, as the legend shows it.
fn quantity(job: &Job, s: &Summary, item: &Item, sheet: u64) -> Option<String> {
    let unit = job.unit.name();
    match item.what() {
        Kind::Count => {
            let total: usize = s
                .counts
                .iter()
                .filter(|r| r.item == item.id && r.sheet == sheet)
                .map(|r| r.total)
                .sum();
            (total > 0).then(|| format!("{total} ea"))
        }
        Kind::Length => {
            let r = s
                .lengths
                .iter()
                .find(|r| r.item == item.id && r.sheet == sheet)?;
            Some(match (r.length, r.order) {
                (Some(v), Some(o)) if (o - v).abs() > 0.005 => {
                    format!("{v:.2} {unit} measured, {o:.2} {unit} to order")
                }
                (Some(v), _) => format!("{v:.2} {unit}"),
                (None, _) => format!("{:.2} in on sheet (no scale)", r.points / 72.0),
            })
        }
        Kind::Area | Kind::Volume => {
            let r = s
                .areas
                .iter()
                .find(|r| r.item == item.id && r.sheet == sheet)?;
            let power = if r.volume { "cu" } else { "sq" };
            Some(match r.quantity {
                Some(v) => format!("{v:.2} {power} {unit}"),
                None => "no scale".to_string(),
            })
        }
    }
}

/// The content drawn over one sheet, in display space.
fn overlay(job: &Job, summary: &Summary, sheet: &Sheet, width: f64, height: f64) -> String {
    let mut out = String::new();
    let label = (width.min(height) / 130.0).clamp(4.0, 9.0);
    for item in job.items.iter().filter(|i| !i.hidden) {
        let c = rgb(item.color);
        out.push_str(&format!("{c} RG {c} rg\n"));
        match &item.kind {
            ItemKind::Count(count) => {
                out.push_str("/TKMark gs 1.2 w\n");
                for m in count
                    .marks
                    .iter()
                    .filter(|m| m.sheet == sheet.id && job.counts(m))
                {
                    let r = job.mark_box(item.id, m);
                    out.push_str(&format!(
                        "{} {} {} {} re B\n",
                        n(r[0] - 2.0),
                        n(r[1] - 2.0),
                        n(r[2] - r[0] + 4.0),
                        n(r[3] - r[1] + 4.0)
                    ));
                }
            }
            ItemKind::Length(l) => {
                out.push_str("/TKRun gs 2.5 w 1 J 1 j\n");
                for run in l.runs.iter().filter(|r| r.sheet == sheet.id) {
                    for p in &run.paths {
                        for (i, q) in p.iter().enumerate() {
                            out.push_str(&format!(
                                "{} {} {}\n",
                                n(q[0]),
                                n(q[1]),
                                if i == 0 { "m" } else { "l" }
                            ));
                        }
                        out.push_str("S\n");
                    }
                    let first: Option<Point> = run.paths.first().and_then(|p| p.first()).copied();
                    if let Some(at) = first {
                        let length = match job.real(sheet.id, run.length()) {
                            Some(v) => format!("{v:.2} {}", job.unit.name()),
                            None => format!("{:.2} in on sheet", run.length() / 72.0),
                        };
                        let s = if run.name.is_empty() {
                            length
                        } else {
                            format!("{}  {length}", run.name)
                        };
                        out.push_str("/TKText gs\n");
                        text(&mut out, at[0] + 3.0, at[1] - 3.0, label, &s);
                        out.push_str("/TKRun gs\n");
                    }
                }
            }
            ItemKind::Area(a) | ItemKind::Volume(a) => {
                out.push_str("/TKMark gs 1.5 w\n");
                for shape in a.shapes.iter().filter(|s| s.sheet == sheet.id) {
                    path(&mut out, &shape.outline);
                    for h in &shape.holes {
                        path(&mut out, h);
                    }
                    // Even-odd: the cut-outs are left unfilled.
                    out.push_str("B*\n");
                    let power = if shape.depth.is_some() { "cu" } else { "sq" };
                    let mut s = match job.quantity(shape) {
                        Some(v) => format!("{v:.2} {power} {}", job.unit.name()),
                        None => "no scale".to_string(),
                    };
                    if !shape.name.is_empty() {
                        s = format!("{}  {s}", shape.name);
                    }
                    let at = shape.outline.center();
                    out.push_str("/TKText gs\n");
                    text(
                        &mut out,
                        at[0] - helvetica_width(&s, label) / 2.0,
                        at[1],
                        label,
                        &s,
                    );
                    out.push_str("/TKMark gs\n");
                }
            }
        }
    }

    // Parts left out of the count are clouded in red, so the copy shows they were not counted.
    for region in job
        .regions
        .iter()
        .filter(|r| r.sheet == sheet.id && r.kind == RegionKind::Exclude)
    {
        out.push_str("/TKText gs 0.843 0.235 0.235 RG 0.843 0.235 0.235 rg 1.2 w 1 j\n");
        cloud(&mut out, region.rect, (label * 1.6).max(6.0));
        let s = "not counted";
        let (x, y) = (region.rect[0] + label * 0.4, region.rect[1] + label * 0.4);
        out.push_str(&format!(
            "{} {} {} {} re f\n1 1 1 rg\n",
            n(x),
            n(y),
            n(helvetica_width(s, label) + label * 0.8),
            n(label * 1.5)
        ));
        text(&mut out, x + label * 0.4, y + label * 1.1, label, s);
    }

    // The legend: every item with something on this sheet.
    let rows: Vec<(&Item, String)> = job
        .items
        .iter()
        .filter_map(|i| Some((i, quantity(job, summary, i, sheet.id)?)))
        .collect();
    if rows.is_empty() {
        return out;
    }
    let size = (width.min(height) / 95.0).clamp(5.0, 12.0);
    let line = size * 1.45;
    let title = format!("Takeoff: {}", sheet.name);
    let texts: Vec<String> = rows
        .iter()
        .map(|(i, q)| {
            let hidden = if i.hidden { " (not drawn)" } else { "" };
            format!("{}: {q}{hidden}", i.name)
        })
        .collect();
    let widest = texts
        .iter()
        .map(|t| helvetica_width(t, size) + size * 1.6)
        .chain([helvetica_width(&title, size)])
        .fold(0.0, f64::max);
    let pad = size * 0.7;
    let (x, y) = (size, size);
    let (w, h) = (
        widest + pad * 2.0,
        line * (rows.len() + 1) as f64 + pad * 2.0,
    );
    out.push_str("/TKText gs 1 1 1 rg 0.3 0.3 0.3 RG 0.6 w\n");
    out.push_str(&format!("{} {} {} {} re B\n", n(x), n(y), n(w), n(h)));
    out.push_str("0 0 0 rg\n");
    text(&mut out, x + pad, y + pad + size, size, &title);
    for (k, ((item, _), t)) in rows.iter().zip(&texts).enumerate() {
        let base = y + pad + size + line * (k + 1) as f64;
        out.push_str(&format!(
            "{} rg {} {} {} {} re f\n0 0 0 rg\n",
            rgb(item.color),
            n(x + pad),
            n(base - size * 0.8),
            n(size),
            n(size * 0.85)
        ));
        text(&mut out, x + pad + size * 1.6, base, size, t);
    }
    out
}

/// One drawing file with the takeoff of each of its sheets drawn on, as the bytes of a new PDF.
pub fn marked(job: &Job, file: &Path) -> Result<Vec<u8>> {
    let mut doc = crate::open(file)?;
    let invalid = |e: String| TakeoffError::Invalid(format!("{}: {e}", file.display()));
    let summary = job.summary();
    for sheet in job.sheets.iter().filter(|s| s.file == file) {
        let pages = pdfcraft_model::pages(&doc);
        let Some(page) = pages.get(sheet.page) else {
            continue;
        };
        let (base, width, height) = display_matrix(&doc, page);
        let Some(back) = base.invert() else {
            continue;
        };
        let body = overlay(job, &summary, sheet, width, height);
        if body.is_empty() {
            continue;
        }
        let m: Vec<String> = back.0.iter().map(|v| n(*v)).collect();
        let content = format!("q\n{} cm\n{body}Q\n", m.join(" "));
        pdfcraft_edit::stamp(&mut doc, sheet.page, "Takeoff", content.into_bytes())
            .map_err(|e| invalid(e.to_string()))?;
        // The see-through states the marks are drawn with.
        let pages = pdfcraft_model::pages(&doc);
        let Some(page) = pages.get(sheet.page) else {
            continue;
        };
        let mut res = page
            .dict
            .get(b"Resources")
            .map(|r| doc.resolve(r))
            .and_then(|r| r.as_dict().cloned())
            .unwrap_or_default();
        let mut states = res
            .get(b"ExtGState")
            .map(|g| doc.resolve(g))
            .and_then(|g| g.as_dict().cloned())
            .unwrap_or_default();
        for (name, stroke, fill) in [
            ("TKMark", 0.95, 0.22),
            ("TKRun", 0.55, 0.55),
            ("TKText", 1.0, 1.0),
        ] {
            let mut s = Dict::new();
            s.set(b"Type".to_vec(), Object::name("ExtGState"));
            s.set(b"CA".to_vec(), Object::Real(stroke));
            s.set(b"ca".to_vec(), Object::Real(fill));
            states.set(name.as_bytes().to_vec(), Object::Dict(s));
        }
        res.set(b"ExtGState".to_vec(), Object::Dict(states));
        doc.update_dict(page.obj, |d| {
            d.set(b"Resources".to_vec(), Object::Dict(res))
        })
        .map_err(|e| invalid(e.to_string()))?;
    }
    write_full(&doc, &SaveOptions::default()).map_err(|e| invalid(e.to_string()))
}

/// Write a marked-up copy of every drawing file of the job into `dir`, named after the
/// original with `-takeoff` added. Returns the files written.
pub fn export(job: &Job, dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<&Path> = Vec::new();
    for s in &job.sheets {
        if !files.contains(&s.file.as_path()) {
            files.push(&s.file);
        }
    }
    let mut written: Vec<PathBuf> = Vec::new();
    for file in files {
        let bytes = marked(job, file)?;
        let stem = file.file_stem().map_or_else(
            || "drawing".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        // Two drawings of the same name from different folders must not overwrite each other.
        let mut path = dir.join(format!("{stem}-takeoff.pdf"));
        let mut k = 2;
        while written.contains(&path) {
            path = dir.join(format!("{stem}-takeoff-{k}.pdf"));
            k += 1;
        }
        // Never write over a drawing the takeoff is made from, this one or another.
        let source = |p: &Path| {
            job.sheets
                .iter()
                .any(|s| s.file == p || s.previous.as_ref().is_some_and(|old| old.file == p))
        };
        if source(&path) {
            return Err(TakeoffError::Invalid(format!(
                "{} is one of the takeoff's drawings and would be overwritten; choose another folder",
                path.display()
            )));
        }
        std::fs::write(&path, bytes).map_err(|source| TakeoffError::Io {
            path: path.display().to_string(),
            source,
        })?;
        written.push(path);
    }
    Ok(written)
}
