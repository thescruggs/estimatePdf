//! A uniform-grid spatial index over a page's segments.

use std::collections::HashMap;

use crate::{Point, Rect, extract::Segment};

pub struct SegGrid {
    cell: f64,
    map: HashMap<(i32, i32), Vec<u32>>,
}

fn key(cell: f64, p: Point) -> (i32, i32) {
    let c = |v: f64| (v / cell).floor().clamp(-1e9, 1e9) as i32;
    (c(p[0]), c(p[1]))
}

/// Cells along a segment, sampled every half cell. A cell the segment only clips can be missed,
/// so queries pad their radius by half a cell.
fn cells_along(cell: f64, a: Point, b: Point, mut f: impl FnMut((i32, i32))) {
    let len = crate::dist(a, b);
    let steps = ((len / (cell * 0.5)).ceil() as usize).clamp(1, 200_000);
    let mut last = None;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let k = key(cell, [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        if last != Some(k) {
            f(k);
            last = Some(k);
        }
    }
}

impl SegGrid {
    /// Index the segments accepted by `keep`. `cell` is in points.
    pub fn build(segments: &[Segment], cell: f64, mut keep: impl FnMut(&Segment) -> bool) -> Self {
        let cell = if cell.is_finite() && cell > 0.01 {
            cell
        } else {
            4.0
        };
        let mut map: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, s) in segments.iter().enumerate() {
            if keep(s) {
                cells_along(cell, s.a, s.b, |k| map.entry(k).or_default().push(i as u32));
            }
        }
        SegGrid { cell, map }
    }

    fn visit_cells(&self, r: Rect, mut f: impl FnMut(u32)) {
        let (lo, hi) = (key(self.cell, [r[0], r[1]]), key(self.cell, [r[2], r[3]]));
        // A query far larger than the index is answered by scanning the index instead.
        let span = (i64::from(hi.0) - i64::from(lo.0) + 1)
            .saturating_mul(i64::from(hi.1) - i64::from(lo.1) + 1);
        if span > self.map.len() as i64 * 4 {
            for (k, ids) in &self.map {
                if k.0 >= lo.0 && k.0 <= hi.0 && k.1 >= lo.1 && k.1 <= hi.1 {
                    ids.iter().for_each(|i| f(*i));
                }
            }
            return;
        }
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                if let Some(ids) = self.map.get(&(x, y)) {
                    ids.iter().for_each(|i| f(*i));
                }
            }
        }
    }

    /// Visit segment ids that may pass within `radius` of `p`. Ids can repeat and can be
    /// further away: callers check the real distance.
    pub fn near(&self, p: Point, radius: f64, f: impl FnMut(u32)) {
        let r = radius.max(0.0) + self.cell * 0.5;
        self.visit_cells([p[0] - r, p[1] - r, p[0] + r, p[1] + r], f);
    }

    /// Visit segment ids that may touch `rect` (same caveats as [`SegGrid::near`]).
    pub fn in_rect(&self, rect: Rect, f: impl FnMut(u32)) {
        let r = self.cell * 0.5;
        self.visit_cells([rect[0] - r, rect[1] - r, rect[2] + r, rect[3] + r], f);
    }

    /// Visit segment ids that may pass within `radius` of the segment `a`–`b`.
    pub fn along(&self, a: Point, b: Point, radius: f64, mut f: impl FnMut(u32)) {
        // Bounded: an absurd radius must not overflow or walk the whole plane.
        let pad = (radius.max(0.0) / self.cell).ceil().min(50.0) as i32 + 1;
        cells_along(self.cell, a, b, |k| {
            for x in k.0.saturating_sub(pad)..=k.0.saturating_add(pad) {
                for y in k.1.saturating_sub(pad)..=k.1.saturating_add(pad) {
                    if let Some(ids) = self.map.get(&(x, y)) {
                        ids.iter().for_each(|i| f(*i));
                    }
                }
            }
        });
    }
}
