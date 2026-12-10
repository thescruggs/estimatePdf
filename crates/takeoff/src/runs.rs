//! Lengths of linework: totals by style, and the connected run under a picked point.
//!
//! Lengths are in points on the sheet; convert with a [`crate::scale::Scale`]. They are plan
//! lengths: vertical drops and risers are not on the drawing.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::{Point, extract::Page, grid::SegGrid, point_segment_distance};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StyleTotal {
    /// Index into [`Page::styles`].
    pub style: usize,
    pub segments: usize,
    /// Total length in points.
    pub length: f64,
}

fn key(a: Point, b: Point) -> ((i64, i64), (i64, i64)) {
    let q = |p: Point| ((p[0] * 50.0).round() as i64, (p[1] * 50.0).round() as i64);
    let (a, b) = (q(a), q(b));
    if a <= b { (a, b) } else { (b, a) }
}

/// Lines with what is drawn more than once counted once: exact repeats, and lines lying along
/// one another (a line drawn over part of a longer one) joined into the stretch they cover.
fn merged(input: impl IntoIterator<Item = [Point; 2]>) -> Vec<[Point; 2]> {
    let mut seen = HashSet::new();
    let lines: Vec<[Point; 2]> = input
        .into_iter()
        .filter(|l| seen.insert(key(l[0], l[1])))
        .collect();
    // Lines on the same infinite line share a direction and a distance from the origin.
    let mut groups: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        let (mut dx, mut dy) = (l[1][0] - l[0][0], l[1][1] - l[0][1]);
        let len = dx.hypot(dy);
        if len <= 1e-9 || !len.is_finite() {
            continue;
        }
        if dx < 0.0 || (dx == 0.0 && dy < 0.0) {
            (dx, dy) = (-dx, -dy);
        }
        let (ux, uy) = (dx / len, dy / len);
        let offset = l[0][0] * uy - l[0][1] * ux;
        let angle = uy.atan2(ux);
        groups
            .entry((
                (angle * 5000.0).round() as i64,
                (offset * 20.0).round() as i64,
            ))
            .or_default()
            .push(i);
    }
    let mut gone = vec![false; lines.len()];
    let mut joined: Vec<(usize, [Point; 2])> = Vec::new();
    for ids in groups.into_values().filter(|g| g.len() > 1) {
        let first = lines[ids[0]];
        let len = crate::dist(first[0], first[1]);
        let u = [
            (first[1][0] - first[0][0]) / len,
            (first[1][1] - first[0][1]) / len,
        ];
        let along = |p: Point| p[0] * u[0] + p[1] * u[1];
        // Each line as (start, end) along the shared direction, with its own end points.
        let mut spans: Vec<(f64, f64, Point, Point, usize)> = ids
            .iter()
            .map(|i| {
                let l = lines[*i];
                let (a, b) = (along(l[0]), along(l[1]));
                if a <= b {
                    (a, b, l[0], l[1], *i)
                } else {
                    (b, a, l[1], l[0], *i)
                }
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut current = spans[0];
        let mut grew = false;
        for next in &spans[1..] {
            // Overlapping by more than a hair; lines that only meet end to end stay two.
            if next.0 < current.1 - 0.02 {
                if next.1 > current.1 {
                    (current.1, current.3) = (next.1, next.3);
                }
                gone[next.4] = true;
                grew = true;
            } else {
                if grew {
                    gone[current.4] = true;
                    joined.push((current.4, [current.2, current.3]));
                }
                current = *next;
                grew = false;
            }
        }
        if grew {
            gone[current.4] = true;
            joined.push((current.4, [current.2, current.3]));
        }
    }
    // In the order they were given, a joined stretch where its first line was.
    joined.sort_by_key(|j| j.0);
    let mut joined = joined.into_iter().peekable();
    let mut out = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if joined.peek().is_some_and(|j| j.0 == i) {
            out.extend(joined.next().map(|j| j.1));
        } else if !gone[i] {
            out.push(*l);
        }
    }
    out
}

/// Total length of the given segments, counting what is drawn twice in the same place once.
pub fn length(page: &Page, ids: impl IntoIterator<Item = usize>) -> f64 {
    lines(page, ids)
        .iter()
        .map(|l| crate::dist(l[0], l[1]))
        .sum()
}

/// The given segments as plain lines, with what is drawn twice in the same place kept once.
pub fn lines(page: &Page, ids: impl IntoIterator<Item = usize>) -> Vec<[Point; 2]> {
    merged(
        ids.into_iter()
            .filter_map(|i| page.segments.get(i))
            .map(|s| [s.a, s.b]),
    )
}

/// Lines joined end to end into paths, so that a traced run is a few long paths rather than a
/// two-point path per line: a whole line style can be hundreds of thousands of lines, and a
/// run is copied on every edit and undo step.
///
/// Lines are chained where they share an end point exactly. Where more than two lines meet
/// (a tee, a crossing drawn as four lines) a path ends, so no line is drawn twice and none is
/// left out: the paths' total length is the lines'. The same lines in the same order always
/// give the same paths, in the order of the first line of each.
pub fn polylines(lines: &[[Point; 2]]) -> Vec<Vec<Point>> {
    // An end point as a key: exactly the same point, with -0 the same as 0.
    let at = |p: Point| ((p[0] + 0.0).to_bits(), (p[1] + 0.0).to_bits());
    let mut ends: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        ends.entry(at(l[0])).or_default().push(i);
        ends.entry(at(l[1])).or_default().push(i);
    }
    // The one other line that goes on from `p`, if exactly two lines meet there.
    let next = |p: Point, from: usize| -> Option<usize> {
        match ends.get(&at(p))?.as_slice() {
            [a, b] if *a == from => Some(*b),
            [a, b] if *b == from => Some(*a),
            _ => None,
        }
    };
    let mut used = vec![false; lines.len()];
    let mut out = Vec::new();
    for start in 0..lines.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut path = std::collections::VecDeque::from([lines[start][0], lines[start][1]]);
        // Onward from the line's second end, then back from its first.
        for forward in [true, false] {
            let mut from = start;
            loop {
                let end = if forward {
                    path[path.len() - 1]
                } else {
                    path[0]
                };
                let Some(line) = next(end, from).filter(|l| !used[*l]) else {
                    break;
                };
                used[line] = true;
                let [a, b] = lines[line];
                let far = if at(a) == at(end) { b } else { a };
                if forward {
                    path.push_back(far);
                } else {
                    path.push_front(far);
                }
                from = line;
            }
        }
        out.push(Vec::from(path));
    }
    out
}

/// Total stroked length per style, longest first. Fills (text outlines, solid shapes) have no
/// length and are left out.
pub fn style_totals(page: &Page) -> Vec<StyleTotal> {
    let mut totals: Vec<StyleTotal> = page
        .styles
        .iter()
        .enumerate()
        .map(|(style, _)| StyleTotal {
            style,
            segments: 0,
            length: 0.0,
        })
        .collect();
    let mut by_style: HashMap<u32, Vec<[Point; 2]>> = HashMap::new();
    for s in &page.segments {
        if page.style(s).is_some_and(|st| st.stroked()) {
            by_style.entry(s.style).or_default().push([s.a, s.b]);
        }
    }
    for (style, lines) in by_style {
        if let Some(t) = totals.get_mut(style as usize) {
            for l in merged(lines) {
                t.segments += 1;
                t.length += crate::dist(l[0], l[1]);
            }
        }
    }
    totals.retain(|t| t.segments > 0);
    totals.sort_by(|a, b| b.length.total_cmp(&a.length));
    totals
}

/// An index over a page's stroked segments, for picking and tracing.
pub struct RunIndex<'a> {
    pub page: &'a Page,
    grid: std::sync::Arc<SegGrid>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceOptions {
    /// Only follow linework drawn in the seed's style.
    pub same_style: bool,
    /// How close (points) two lines must come to count as joined.
    pub tolerance: f64,
}

impl Default for TraceOptions {
    fn default() -> Self {
        TraceOptions {
            same_style: true,
            tolerance: 0.5,
        }
    }
}

impl<'a> RunIndex<'a> {
    pub fn new(page: &'a Page) -> Self {
        Self::with_grid(page, std::sync::Arc::new(Self::grid(page)))
    }

    /// The index's search grid over a page: the costly part, which can be kept and shared.
    pub fn grid(page: &Page) -> SegGrid {
        let limit = (page.width.hypot(page.height) * 4.0).max(1.0);
        SegGrid::build(&page.segments, 4.0, |s| {
            s.length() <= limit && page.style(s).is_some_and(|st| st.stroked())
        })
    }

    /// An index over `page` using a grid built for that same page with [`RunIndex::grid`].
    pub fn with_grid(page: &'a Page, grid: std::sync::Arc<SegGrid>) -> Self {
        RunIndex { page, grid }
    }

    /// The stroked segment nearest to `at`, within `radius` points.
    pub fn pick(&self, at: Point, radius: f64) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        self.grid.near(at, radius, |i| {
            if let Some(s) = self.page.segments.get(i as usize) {
                let d = point_segment_distance(at, s.a, s.b);
                if d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, i as usize));
                }
            }
        });
        best.map(|(_, i)| i)
    }

    /// Every stroked segment on the page drawn in the same style as `seed`.
    pub fn same_style(&self, seed: usize) -> Vec<usize> {
        let Some(style) = self.page.segments.get(seed).map(|s| s.style) else {
            return Vec::new();
        };
        self.page
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.style == style)
            .map(|(i, _)| i)
            .collect()
    }

    /// The run containing `seed`: every segment reachable through touching ends, including a
    /// line that ends on the middle of another (a tee). Lines that merely cross are not joined.
    pub fn trace(&self, seed: usize, options: &TraceOptions) -> Vec<usize> {
        let Some(style) = self.page.segments.get(seed).map(|s| s.style) else {
            return Vec::new();
        };
        let tol = if options.tolerance.is_finite() && options.tolerance > 0.0 {
            options.tolerance
        } else {
            0.5
        };
        let mut seen: HashSet<usize> = HashSet::from([seed]);
        let mut queue = vec![seed];
        let mut found: Vec<u32> = Vec::new();
        while let Some(i) = queue.pop() {
            let Some(s) = self.page.segments.get(i).copied() else {
                continue;
            };
            found.clear();
            // Lines passing through one of this segment's ends…
            for end in [s.a, s.b] {
                self.grid.near(end, tol, |j| {
                    if let Some(t) = self.page.segments.get(j as usize)
                        && point_segment_distance(end, t.a, t.b) <= tol
                    {
                        found.push(j);
                    }
                });
            }
            // …and lines that end on this segment.
            self.grid.along(s.a, s.b, tol, |j| {
                if let Some(t) = self.page.segments.get(j as usize)
                    && (point_segment_distance(t.a, s.a, s.b) <= tol
                        || point_segment_distance(t.b, s.a, s.b) <= tol)
                {
                    found.push(j);
                }
            });
            for j in &found {
                let j = *j as usize;
                if options.same_style && self.page.segments.get(j).is_none_or(|t| t.style != style)
                {
                    continue;
                }
                if seen.insert(j) {
                    queue.push(j);
                }
            }
        }
        let mut ids: Vec<usize> = seen.into_iter().collect();
        ids.sort_unstable();
        ids
    }
}
