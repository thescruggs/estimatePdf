//! What changed between a sheet and its revision.
//!
//! Linework is compared by position: a line of one drawing that the other has no linework under
//! is a change. Lines that were only split or re-ordered by the CAD export still lie on each
//! other and are not changes. Text is compared line by line. The result is what to draw (lines
//! added and removed) and the boxes to look at, so the takeoff inside them can be checked.

use std::collections::{HashMap, HashSet};

use crate::{
    Point, Rect,
    extract::{Page, Segment},
    grid::SegGrid,
    job::{ItemKind, Job},
    point_segment_distance,
};

/// No more changed lines than this are kept for drawing; the boxes still cover all of them.
const MAX_LINES: usize = 300_000;
/// Changes closer together than this are one box.
const CELL: f64 = 18.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    /// Linework the revision has and the earlier drawing doesn't.
    pub added: Vec<[Point; 2]>,
    /// Linework the earlier drawing had and the revision doesn't.
    pub removed: Vec<[Point; 2]>,
    /// Text that is new or reads differently, and text that is gone.
    pub added_text: Vec<Rect>,
    pub removed_text: Vec<Rect>,
    /// The places that changed, each a box around changes that are close together.
    pub boxes: Vec<Rect>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Whether a box on the sheet overlaps a change.
    pub fn touches(&self, r: Rect) -> bool {
        self.boxes
            .iter()
            .any(|b| r[0] <= b[2] && r[2] >= b[0] && r[1] <= b[3] && r[3] >= b[1])
    }
}

/// The segments of `of` that `other` has no linework under.
fn lone<'a>(of: &'a Page, other: &Page, tol: f64) -> Vec<&'a Segment> {
    // A broken file's absurdly long segment would fill every cell of the grid; none that
    // long is linework on the sheet.
    let limit = (other.width.hypot(other.height) * 4.0).max(1.0);
    let grid = SegGrid::build(&other.segments, 4.0, |s| s.length() <= limit);
    let covered = |p: Point| {
        let mut hit = false;
        grid.near(p, tol, |j| {
            if !hit
                && let Some(t) = other.segments.get(j as usize)
                && point_segment_distance(p, t.a, t.b) <= tol
            {
                hit = true;
            }
        });
        hit
    };
    of.segments
        .iter()
        .filter(|s| {
            s.a[0].is_finite() && s.a[1].is_finite() && s.b[0].is_finite() && s.b[1].is_finite()
        })
        .filter(|s| {
            // Checked all along its length, so a gap cut out of a line is seen.
            let steps = ((s.length() / (tol * 4.0).max(1.0)).ceil() as usize).clamp(2, 400);
            !(0..=steps).all(|i| {
                let t = i as f64 / steps as f64;
                covered([
                    s.a[0] + (s.b[0] - s.a[0]) * t,
                    s.a[1] + (s.b[1] - s.a[1]) * t,
                ])
            })
        })
        .collect()
}

fn lone_text(of: &Page, other: &Page, tol: f64) -> Vec<Rect> {
    let mut by_text: HashMap<&str, Vec<Rect>> = HashMap::new();
    for t in &other.texts {
        by_text.entry(t.text.as_str()).or_default().push(t.rect);
    }
    let near = |a: Rect, b: Rect| (0..4).all(|i| (a[i] - b[i]).abs() <= tol.max(1.0) * 2.0);
    of.texts
        .iter()
        .filter(|t| {
            !by_text
                .get(t.text.as_str())
                .is_some_and(|rects| rects.iter().any(|r| near(*r, t.rect)))
        })
        .map(|t| t.rect)
        .collect()
}

/// Compare a sheet's earlier drawing with its revision. Lines within `tol` points of the other
/// drawing's linework are taken as unchanged.
pub fn diff(old: &Page, new: &Page, tol: f64) -> Diff {
    let tol = if tol.is_finite() && tol > 0.0 {
        tol
    } else {
        0.5
    };
    let added = lone(new, old, tol);
    let removed = lone(old, new, tol);
    let added_text = lone_text(new, old, tol);
    let removed_text = lone_text(old, new, tol);

    // Group what changed into boxes: changes in neighbouring cells belong together.
    let cell = |p: Point| ((p[0] / CELL).floor() as i64, (p[1] / CELL).floor() as i64);
    let mut pieces: Vec<(Point, Rect)> = Vec::new();
    for s in added.iter().chain(&removed) {
        let r = [
            s.a[0].min(s.b[0]),
            s.a[1].min(s.b[1]),
            s.a[0].max(s.b[0]),
            s.a[1].max(s.b[1]),
        ];
        // A long line is filed under several cells, so changes along it join up.
        let steps = ((s.length() / CELL).ceil() as usize).clamp(1, 400);
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let p = [
                s.a[0] + (s.b[0] - s.a[0]) * t,
                s.a[1] + (s.b[1] - s.a[1]) * t,
            ];
            pieces.push((p, r));
        }
    }
    for r in added_text.iter().chain(&removed_text) {
        pieces.push(([(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0], *r));
    }
    let cells: HashSet<(i64, i64)> = pieces.iter().map(|p| cell(p.0)).collect();
    let mut group: HashMap<(i64, i64), usize> = HashMap::new();
    let mut groups = 0;
    for start in &cells {
        if group.contains_key(start) {
            continue;
        }
        let mut stack = vec![*start];
        group.insert(*start, groups);
        while let Some(c) = stack.pop() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let n = (c.0 + dx, c.1 + dy);
                    if cells.contains(&n) && !group.contains_key(&n) {
                        group.insert(n, groups);
                        stack.push(n);
                    }
                }
            }
        }
        groups += 1;
    }
    let mut boxes: Vec<Option<Rect>> = vec![None; groups];
    for (p, r) in &pieces {
        let Some(g) = group.get(&cell(*p)) else {
            continue;
        };
        boxes[*g] = Some(match boxes[*g] {
            None => *r,
            Some(b) => [
                b[0].min(r[0]),
                b[1].min(r[1]),
                b[2].max(r[2]),
                b[3].max(r[3]),
            ],
        });
    }
    let mut boxes: Vec<Rect> = boxes
        .into_iter()
        .flatten()
        .map(|b| [b[0] - 4.0, b[1] - 4.0, b[2] + 4.0, b[3] + 4.0])
        .collect();
    boxes.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));

    let line = |s: &&Segment| [s.a, s.b];
    Diff {
        added: added.iter().take(MAX_LINES).map(line).collect(),
        removed: removed.iter().take(MAX_LINES).map(line).collect(),
        added_text,
        removed_text,
        boxes,
    }
}

/// How many counted symbols, runs and areas on a sheet lie where the drawing changed: the ones
/// to check after a revision.
pub fn affected(job: &Job, sheet: u64, diff: &Diff) -> usize {
    let mut n = 0;
    for item in &job.items {
        match &item.kind {
            ItemKind::Count(c) => {
                n += c
                    .marks
                    .iter()
                    .filter(|m| m.sheet == sheet && job.counts(m))
                    .filter(|m| diff.touches(job.mark_box(item.id, m)))
                    .count();
            }
            ItemKind::Length(l) => {
                n +=
                    l.runs
                        .iter()
                        .filter(|r| r.sheet == sheet)
                        .filter(|r| {
                            r.paths.iter().flat_map(|p| p.windows(2)).any(|w| {
                                diff.touches(crate::rect_of([w[0], w[1]]).unwrap_or([0.0; 4]))
                            })
                        })
                        .count();
            }
            ItemKind::Area(a) | ItemKind::Volume(a) => {
                n += a
                    .shapes
                    .iter()
                    .filter(|s| s.sheet == sheet && diff.touches(s.outline.bounds()))
                    .count();
            }
        }
    }
    n
}
