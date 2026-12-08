//! Column lines: the structural grid a plan is drawn on, and the part of the building two
//! sheets both show.
//!
//! A grid line is found from its bubble: a circle with a short label (`A`, `B.1`, `7`) written
//! in it, at the end of a long horizontal or vertical line. Two sheets that name the same grid
//! lines show the same part of the building between them, and the shared lines say how one
//! sheet's coordinates map to the other's, whatever their scales.
//!
//! This is a reading of the drawing to be confirmed, not a fact: labels drawn as linework are
//! not seen, nor are grids at an angle, and two sheets with the same grids may be different
//! floors.

use std::collections::HashMap;

use serde::Serialize;

use crate::{Point, Rect, extract::Page};

/// Bubbles are between these sizes across, in points.
const MIN_DIAMETER: f64 = 8.0;
const MAX_DIAMETER: f64 = 110.0;
/// A grid line runs at least this many bubble radii from its bubble.
const MIN_REACH: f64 = 6.0;
/// The overlap is this much larger than the grid lines that bound it (points on the sheet it is
/// drawn on), so that what sits on a boundary line is inside.
const PAD: f64 = 3.0;

/// One named grid line on a sheet.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GridLine {
    pub label: String,
    /// Runs up and down the sheet (`at` is its x); otherwise across (`at` is its y).
    pub vertical: bool,
    pub at: f64,
    /// The centre of its bubble.
    pub bubble: Point,
    /// How much line was found running from the bubble, in points.
    pub length: f64,
}

struct Bubble {
    center: Point,
    radius: f64,
}

/// Painted paths that are whole circles of a bubble's size.
fn bubbles(page: &Page) -> Vec<Bubble> {
    // Each path's box and segment count first: few paths are worth a closer look.
    let mut boxes: HashMap<u32, (Rect, usize)> = HashMap::new();
    for s in &page.segments {
        let e = boxes
            .entry(s.path)
            .or_insert(([s.a[0], s.a[1], s.a[0], s.a[1]], 0));
        for p in [s.a, s.b] {
            e.0 = [
                e.0[0].min(p[0]),
                e.0[1].min(p[1]),
                e.0[2].max(p[0]),
                e.0[3].max(p[1]),
            ];
        }
        e.1 += 1;
    }
    let round = |r: &Rect, n: usize| {
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        (8..=720).contains(&n)
            && (MIN_DIAMETER..=MAX_DIAMETER).contains(&w)
            && (w - h).abs() <= 0.08 * w.max(h)
    };
    let mut points: HashMap<u32, Vec<Point>> = boxes
        .iter()
        .filter(|(_, (r, n))| round(r, *n))
        .map(|(path, _)| (*path, Vec::new()))
        .collect();
    for s in &page.segments {
        if let Some(list) = points.get_mut(&s.path) {
            list.push(s.a);
            list.push(s.b);
        }
    }
    let mut out: Vec<Bubble> = Vec::new();
    let mut paths: Vec<(&u32, &Vec<Point>)> = points.iter().collect();
    paths.sort_by_key(|p| *p.0);
    for (path, list) in paths {
        let r = boxes[path].0;
        let center = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
        let radius = (r[2] - r[0] + r[3] - r[1]) / 4.0;
        // Every point on the circle, and all the way round it.
        let mut sectors = [false; 12];
        let on_circle = list.iter().all(|p| {
            let (dx, dy) = (p[0] - center[0], p[1] - center[1]);
            let turn = (dy.atan2(dx) / std::f64::consts::TAU + 0.5).clamp(0.0, 0.999_999);
            sectors[(turn * 12.0) as usize] = true;
            (dx.hypot(dy) - radius).abs() <= 0.08 * radius
        });
        let around = sectors.iter().filter(|s| **s).count();
        let known = out
            .iter()
            .any(|b| crate::dist(b.center, center) < 0.3 * radius);
        if on_circle && around >= 11 && !known {
            out.push(Bubble { center, radius });
        }
    }
    out
}

/// A grid label as written: short, letters and digits. `None` for anything else.
fn label(text: &str) -> Option<String> {
    let t = text.trim();
    let n = t.chars().count();
    let fits = (1..=5).contains(&n)
        && t.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '\''))
        && t.chars().any(char::is_alphanumeric);
    fits.then(|| t.to_uppercase())
}

/// The named grid lines of a sheet: the vertical ones from left to right, then the horizontal
/// ones from the top down. Empty when the sheet has no grid that can be read.
pub fn columns(page: &Page) -> Vec<GridLine> {
    let bubbles = bubbles(page);
    if bubbles.is_empty() {
        return Vec::new();
    }
    // Straight lines along the sheet's axes: (where, from, to).
    let mut vertical: Vec<(f64, f64, f64)> = Vec::new();
    let mut horizontal: Vec<(f64, f64, f64)> = Vec::new();
    for s in page.segments.iter().filter(|s| !s.curve) {
        let (dx, dy) = ((s.b[0] - s.a[0]).abs(), (s.b[1] - s.a[1]).abs());
        if dy >= 0.5 && dx <= 0.01 * dy {
            vertical.push((
                (s.a[0] + s.b[0]) / 2.0,
                s.a[1].min(s.b[1]),
                s.a[1].max(s.b[1]),
            ));
        } else if dx >= 0.5 && dy <= 0.01 * dx {
            horizontal.push((
                (s.a[1] + s.b[1]) / 2.0,
                s.a[0].min(s.b[0]),
                s.a[0].max(s.b[0]),
            ));
        }
    }
    // The line running from a bubble one way and not the other: how much of it, if it is one.
    let reach = |lines: &[(f64, f64, f64)], across: f64, along: f64, r: f64| -> Option<f64> {
        let tol = (0.2 * r).max(1.0);
        let (mut before, mut after) = (0.0, 0.0);
        let (mut near_before, mut near_after) = (f64::INFINITY, f64::INFINITY);
        for &(_, from, to) in lines.iter().filter(|l| (l.0 - across).abs() <= tol) {
            if to <= along - 0.8 * r {
                before += to - from;
                near_before = near_before.min(along - to);
            } else if from >= along + 0.8 * r {
                after += to - from;
                near_after = near_after.min(from - along);
            }
        }
        let (long, short, near) = if before >= after {
            (before, after, near_before)
        } else {
            (after, before, near_after)
        };
        (long >= MIN_REACH * r && short <= r && near <= 3.0 * r).then_some(long)
    };
    let mut best: HashMap<(String, bool), GridLine> = HashMap::new();
    for b in &bubbles {
        let name = page
            .texts
            .iter()
            .filter_map(|t| {
                let c = [(t.rect[0] + t.rect[2]) / 2.0, (t.rect[1] + t.rect[3]) / 2.0];
                let d = crate::dist(c, b.center);
                (d <= 0.7 * b.radius).then_some((d, label(&t.text)?))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let Some((_, name)) = name else {
            continue;
        };
        let up = reach(&vertical, b.center[0], b.center[1], b.radius);
        let side = reach(&horizontal, b.center[1], b.center[0], b.radius);
        let (is_vertical, length) = match (up, side) {
            (Some(v), Some(h)) => (v >= h, v.max(h)),
            (Some(v), None) => (true, v),
            (None, Some(h)) => (false, h),
            (None, None) => continue,
        };
        let line = GridLine {
            label: name.clone(),
            vertical: is_vertical,
            at: if is_vertical {
                b.center[0]
            } else {
                b.center[1]
            },
            bubble: b.center,
            length,
        };
        // A label used twice (a key plan beside the plan): the longer line is the plan's.
        let slot = best.entry((name, is_vertical)).or_insert(line.clone());
        if line.length > slot.length {
            *slot = line;
        }
    }
    let mut out: Vec<GridLine> = best.into_values().collect();
    out.sort_by(|a, b| {
        b.vertical
            .cmp(&a.vertical)
            .then(a.at.total_cmp(&b.at))
            .then(a.label.cmp(&b.label))
    });
    out
}

/// The part of the building two sheets both show, from the grid lines they share.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Overlap {
    /// The shared part on the first sheet and on the second.
    pub a: Rect,
    pub b: Rect,
    /// The first and last shared grid lines across the sheet, and down it.
    pub across: [String; 2],
    pub down: [String; 2],
    /// Points on the first sheet per point on the second: 1 when they are at the same scale.
    pub scale: f64,
    /// Neither sheet has a grid line the other lacks: the same plan twice (another floor,
    /// another trade's sheet), not two plans that meet.
    pub whole: bool,
}

/// `a = scale × b + shift` through the pairs, by least squares.
fn fit(pairs: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = pairs.len() as f64;
    let (ma, mb) = (
        pairs.iter().map(|p| p.0).sum::<f64>() / n,
        pairs.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let var: f64 = pairs.iter().map(|p| (p.1 - mb).powi(2)).sum();
    if pairs.len() < 2 || var < 1.0 {
        return None;
    }
    let scale = pairs.iter().map(|p| (p.0 - ma) * (p.1 - mb)).sum::<f64>() / var;
    let shift = ma - scale * mb;
    let span = pairs.iter().map(|p| (p.0 - ma).abs()).fold(0.0, f64::max);
    let fits = pairs
        .iter()
        .all(|p| (scale * p.1 + shift - p.0).abs() <= (0.01 * span).max(3.0));
    (scale.is_finite() && scale > 0.0 && fits).then_some((scale, shift))
}

/// Where two sheets show the same part of the building: the box bounded by the grid lines both
/// name, on each sheet. `None` unless they share at least two lines each way, laid out alike.
pub fn overlap(a: &[GridLine], b: &[GridLine]) -> Option<Overlap> {
    let shared = |vertical: bool| -> Vec<(&GridLine, &GridLine)> {
        a.iter()
            .filter(|l| l.vertical == vertical)
            .filter_map(|l| {
                let other = b
                    .iter()
                    .find(|o| o.vertical == vertical && o.label == l.label)?;
                Some((l, other))
            })
            .collect()
    };
    let (across, down) = (shared(true), shared(false));
    let at = |pairs: &[(&GridLine, &GridLine)]| -> Vec<(f64, f64)> {
        pairs.iter().map(|(l, o)| (l.at, o.at)).collect()
    };
    let (sx, _) = fit(&at(&across))?;
    let (sy, _) = fit(&at(&down))?;
    if (sx / sy - 1.0).abs() > 0.03 {
        return None;
    }
    let scale = (sx + sy) / 2.0;
    let span = |pairs: &[(&GridLine, &GridLine)], first: bool| -> (f64, f64) {
        let at = |p: &(&GridLine, &GridLine)| if first { p.0.at } else { p.1.at };
        let lo = pairs.iter().map(at).fold(f64::INFINITY, f64::min);
        let hi = pairs.iter().map(at).fold(f64::NEG_INFINITY, f64::max);
        (lo, hi)
    };
    let rect = |first: bool| -> Rect {
        let pad = if first { PAD * scale.max(1.0) } else { PAD };
        let (x, y) = (span(&across, first), span(&down, first));
        [x.0 - pad, y.0 - pad, x.1 + pad, y.1 + pad]
    };
    let ends = |pairs: &[(&GridLine, &GridLine)]| -> [String; 2] {
        let first = pairs.iter().min_by(|p, q| p.0.at.total_cmp(&q.0.at));
        let last = pairs.iter().max_by(|p, q| p.0.at.total_cmp(&q.0.at));
        [first, last].map(|p| p.map_or(String::new(), |p| p.0.label.clone()))
    };
    Some(Overlap {
        a: rect(true),
        b: rect(false),
        across: ends(&across),
        down: ends(&down),
        scale,
        whole: across.len() + down.len() == a.len() && a.len() == b.len(),
    })
}

/// A sheet's grid, for comparing sheets: its id, the zone it is in, and its grid lines.
pub struct Gridded<'a> {
    pub sheet: u64,
    pub zone: &'a str,
    pub lines: &'a [GridLine],
}

/// Part of a sheet that an earlier sheet also shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Duplicate {
    /// The later sheet, and the part of it that is drawn twice.
    pub sheet: u64,
    pub rect: Rect,
    /// The earlier sheet that shows it too.
    pub other: u64,
    pub overlap: Overlap,
}

/// Every part of a sheet that an earlier sheet in the list also shows. Sheets in different
/// zones (floors, buildings) are not compared. Counting everything on the first sheet of a pair
/// and leaving these parts out of the later ones counts each thing once.
pub fn duplicates(sheets: &[Gridded]) -> Vec<Duplicate> {
    let mut out = Vec::new();
    for (i, later) in sheets.iter().enumerate() {
        for earlier in &sheets[..i] {
            if earlier.zone != later.zone {
                continue;
            }
            if let Some(overlap) = overlap(earlier.lines, later.lines) {
                out.push(Duplicate {
                    sheet: later.sheet,
                    rect: overlap.b,
                    other: earlier.sheet,
                    overlap,
                });
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{extract_page, synth::pdf};

    const FONT: &str = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";

    /// A circle of radius `r` about (`x`, `y`), as four curves.
    pub fn circle(x: f64, y: f64, r: f64) -> String {
        let k = 0.552_284_75 * r;
        format!(
            "{} {y} m {} {} {} {} {x} {} c {} {} {} {} {} {y} c {} {} {} {} {x} {} c {} {} {} {} {} {y} c h S\n",
            x + r,
            x + r,
            y + k,
            x + k,
            y + r,
            y + r,
            x - k,
            y + r,
            x - r,
            y + k,
            x - r,
            x - r,
            y - k,
            x - k,
            y - r,
            y - r,
            x + k,
            y - r,
            x + r,
            y - k,
            x + r,
        )
    }

    /// The content of a `w`×`h` plan on a grid: vertical lines at the given x with their
    /// bubbles along the top, horizontal lines at the given y (PDF space, from the bottom) with
    /// theirs down the left.
    pub fn plan(w: f64, h: f64, across: &[(&str, f64)], down: &[(&str, f64)]) -> String {
        let r = 12.0;
        let mut out = String::from("0.5 w\n");
        let name = |text: &str, x: f64, y: f64| {
            format!(
                "BT /F1 10 Tf 1 0 0 1 {} {} Tm ({text}) Tj ET\n",
                x - 2.8 * text.len() as f64,
                y - 3.6
            )
        };
        for (text, x) in across {
            let top = h - 40.0;
            out += &circle(*x, top, r);
            out += &name(text, *x, top);
            out += &format!("{x} {} m {x} 30 l S\n", top - r);
        }
        for (text, y) in down {
            out += &circle(40.0, *y, r);
            out += &name(text, 40.0, *y);
            out += &format!("{} {y} m {} {y} l S\n", 40.0 + r, w - 30.0);
        }
        out
    }

    fn page(w: f64, h: f64, content: &str) -> Page {
        extract_page(&pdf(w, h, "", FONT, content, &[]), 0).unwrap()
    }

    #[test]
    fn grid_lines_are_read_from_their_bubbles() {
        // A door tag (a circle with a number, no line), a circle with no label on a line, and
        // a line crossing a circle are not grid lines.
        let mut content = plan(
            600.0,
            400.0,
            &[("1", 100.0), ("2", 250.0), ("2.5", 320.0), ("3", 400.0)],
            &[("A", 300.0), ("B", 180.0), ("C", 80.0)],
        );
        content += &circle(500.0, 200.0, 9.0);
        content += "BT /F1 8 Tf 1 0 0 1 494 197 Tm (101) Tj ET\n";
        content += &circle(480.0, 360.0, 12.0);
        content += "480 348 m 480 30 l S\n";
        content += &circle(550.0, 250.0, 12.0);
        content += "BT /F1 10 Tf 1 0 0 1 547 246 Tm (X) Tj ET\n550 380 m 550 30 l S\n";
        let lines = columns(&page(600.0, 400.0, &content));
        let read: Vec<(&str, bool, i64)> = lines
            .iter()
            .map(|l| (l.label.as_str(), l.vertical, l.at.round() as i64))
            .collect();
        // Display space has its origin at the top: y 300 from the bottom is 100 from the top.
        assert_eq!(
            read,
            vec![
                ("1", true, 100),
                ("2", true, 250),
                ("2.5", true, 320),
                ("3", true, 400),
                ("A", false, 100),
                ("B", false, 220),
                ("C", false, 320),
            ]
        );
        // A sheet with no bubbles has no grid.
        assert!(columns(&page(600.0, 400.0, "10 10 m 500 10 l S 10 10 m 10 300 l S")).is_empty());
    }

    #[test]
    fn sheets_that_share_grid_lines_overlap_between_them() {
        let down = [("A", 300.0), ("B", 180.0), ("C", 80.0)];
        let west = columns(&page(
            600.0,
            400.0,
            &plan(
                600.0,
                400.0,
                &[("1", 100.0), ("2", 250.0), ("3", 400.0), ("4", 520.0)],
                &down,
            ),
        ));
        // The east sheet starts at grid 3, and is drawn at one and a half times the scale.
        let big = [("A", 450.0), ("B", 270.0), ("C", 120.0)];
        let east = columns(&page(
            900.0,
            600.0,
            &plan(
                900.0,
                600.0,
                &[("3", 120.0), ("4", 300.0), ("5", 520.0), ("6", 700.0)],
                &big,
            ),
        ));
        let o = overlap(&west, &east).expect("they share 3-4 and A-C");
        assert_eq!(o.across, ["3".to_string(), "4".to_string()]);
        assert_eq!(o.down, ["A".to_string(), "C".to_string()]);
        assert!(!o.whole);
        assert!((o.scale - 1.0 / 1.5).abs() < 1e-6, "{}", o.scale);
        let near = |r: Rect, want: Rect| r.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(near(o.a, [397.0, 97.0, 523.0, 323.0]), "{:?}", o.a);
        assert!(near(o.b, [117.0, 147.0, 303.0, 483.0]), "{:?}", o.b);

        // The same plan twice is told apart from two plans that meet.
        let again = overlap(&west, &west).unwrap();
        assert!(again.whole && (again.scale - 1.0).abs() < 1e-9);

        // One shared line across is a match line, not an overlap; and shared names laid out
        // differently are not the same grid.
        let next = columns(&page(
            600.0,
            400.0,
            &plan(600.0, 400.0, &[("4", 100.0), ("5", 300.0)], &down),
        ));
        assert_eq!(overlap(&west, &next), None);
        let other = columns(&page(
            600.0,
            400.0,
            &plan(
                600.0,
                400.0,
                &[("1", 100.0), ("2", 150.0), ("3", 500.0)],
                &down,
            ),
        ));
        assert_eq!(overlap(&west, &other), None);
        // Across a set: each later sheet is offered the part an earlier one shows; sheets in
        // different zones are not compared.
        let set = |zone: &'static str| {
            [
                Gridded {
                    sheet: 1,
                    zone: "",
                    lines: &west,
                },
                Gridded {
                    sheet: 2,
                    zone,
                    lines: &east,
                },
                Gridded {
                    sheet: 3,
                    zone: "",
                    lines: &next,
                },
            ]
        };
        let found = duplicates(&set(""));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].sheet, found[0].other), (2, 1));
        assert_eq!(found[0].rect, o.b);
        assert!(duplicates(&set("Level 2")).is_empty());

        let stretched = columns(&page(
            600.0,
            400.0,
            &plan(600.0, 400.0, &[("3", 100.0), ("4", 400.0)], &down),
        ));
        assert_eq!(overlap(&west, &stretched), None);
    }
}
