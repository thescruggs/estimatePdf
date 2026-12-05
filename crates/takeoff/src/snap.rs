//! Snapping a clicked point to the drawing: line ends first, then crossings, then the nearest
//! point on a line. Manual measurements and calibration use it so clicks land on the linework.

use crate::{Point, dist, extract::Page, grid::SegGrid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    /// The end of a line (also a corner, where two lines meet).
    End,
    /// Where two lines cross.
    Cross,
    /// The nearest point on a line.
    Line,
    /// Nothing nearby: the point as given.
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub point: Point,
    pub kind: SnapKind,
}

/// A page's linework indexed for snapping. It holds no reference to the page, so it can be kept
/// beside it; pass the same page to [`Snapper::snap`].
pub struct Snapper {
    grid: SegGrid,
}

/// Crossings are searched among at most this many nearby lines.
const CROSS_LIMIT: usize = 48;

fn project(p: Point, a: Point, b: Point) -> Point {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    if len2 <= f64::EPSILON {
        return a;
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    [a[0] + t * dx, a[1] + t * dy]
}

fn crossing(a: [Point; 2], b: [Point; 2]) -> Option<Point> {
    let (r, s) = (
        [a[1][0] - a[0][0], a[1][1] - a[0][1]],
        [b[1][0] - b[0][0], b[1][1] - b[0][1]],
    );
    let den = r[0] * s[1] - r[1] * s[0];
    if den.abs() <= 1e-9 {
        return None;
    }
    let d = [b[0][0] - a[0][0], b[0][1] - a[0][1]];
    let t = (d[0] * s[1] - d[1] * s[0]) / den;
    let u = (d[0] * r[1] - d[1] * r[0]) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u))
        .then(|| [a[0][0] + t * r[0], a[0][1] + t * r[1]])
}

impl Snapper {
    pub fn new(page: &Page) -> Self {
        let limit = (page.width.hypot(page.height) * 4.0).max(1.0);
        Snapper {
            grid: SegGrid::build(&page.segments, 4.0, |s| s.length() <= limit),
        }
    }

    /// Snap `at` to linework within `radius` points.
    pub fn snap(&self, page: &Page, at: Point, radius: f64) -> Snap {
        let free = Snap {
            point: at,
            kind: SnapKind::Free,
        };
        if !(radius.is_finite() && radius > 0.0 && at[0].is_finite() && at[1].is_finite()) {
            return free;
        }
        let mut ids: Vec<u32> = Vec::new();
        self.grid.near(at, radius, |i| ids.push(i));
        ids.sort_unstable();
        ids.dedup();
        let mut end: Option<(f64, Point)> = None;
        let mut line: Option<(f64, Point)> = None;
        let mut near: Vec<[Point; 2]> = Vec::new();
        let closer = |best: &mut Option<(f64, Point)>, p: Point| {
            let d = dist(at, p);
            if d <= radius && best.is_none_or(|(b, _)| d < b) {
                *best = Some((d, p));
            }
        };
        for i in &ids {
            let Some(s) = page.segments.get(*i as usize) else {
                continue;
            };
            closer(&mut end, s.a);
            closer(&mut end, s.b);
            let on = project(at, s.a, s.b);
            if dist(at, on) <= radius {
                closer(&mut line, on);
                if near.len() < CROSS_LIMIT {
                    near.push([s.a, s.b]);
                }
            }
        }
        if let Some((_, point)) = end {
            return Snap {
                point,
                kind: SnapKind::End,
            };
        }
        let mut cross: Option<(f64, Point)> = None;
        for (n, a) in near.iter().enumerate() {
            for b in near.iter().skip(n + 1) {
                if let Some(p) = crossing(*a, *b) {
                    closer(&mut cross, p);
                }
            }
        }
        if let Some((_, point)) = cross {
            return Snap {
                point,
                kind: SnapKind::Cross,
            };
        }
        match line {
            Some((_, point)) => Snap {
                point,
                kind: SnapKind::Line,
            },
            None => free,
        }
    }
}
