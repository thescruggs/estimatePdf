//! Lengths of linework: totals by style, and the connected run under a picked point.
//!
//! Lengths are in points on the sheet; convert with a [`crate::scale::Scale`]. They are plan
//! lengths: vertical drops and risers are not on the drawing.

use std::collections::HashSet;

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

/// Total length of the given segments, counting a line drawn twice in the same place once.
pub fn length(page: &Page, ids: impl IntoIterator<Item = usize>) -> f64 {
    let mut seen = HashSet::new();
    let mut total = 0.0;
    for i in ids {
        if let Some(s) = page.segments.get(i)
            && seen.insert(key(s.a, s.b))
        {
            total += s.length();
        }
    }
    total
}

/// The given segments as plain lines, with a line drawn twice in the same place kept once.
pub fn lines(page: &Page, ids: impl IntoIterator<Item = usize>) -> Vec<[Point; 2]> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter_map(|i| page.segments.get(i))
        .filter(|s| seen.insert(key(s.a, s.b)))
        .map(|s| [s.a, s.b])
        .collect()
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
    let mut seen = HashSet::new();
    for s in &page.segments {
        if !page.style(s).is_some_and(|st| st.stroked()) || !seen.insert((s.style, key(s.a, s.b))) {
            continue;
        }
        if let Some(t) = totals.get_mut(s.style as usize) {
            t.segments += 1;
            t.length += s.length();
        }
    }
    totals.retain(|t| t.segments > 0);
    totals.sort_by(|a, b| b.length.total_cmp(&a.length));
    totals
}

/// An index over a page's stroked segments, for picking and tracing.
pub struct RunIndex<'a> {
    pub page: &'a Page,
    grid: SegGrid,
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
        let limit = (page.width.hypot(page.height) * 4.0).max(1.0);
        let grid = SegGrid::build(&page.segments, 4.0, |s| {
            s.length() <= limit && page.style(s).is_some_and(|st| st.stroked())
        });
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
