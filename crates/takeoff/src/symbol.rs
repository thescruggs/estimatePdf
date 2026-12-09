//! Symbol counting: pick a symbol's linework from a region, then find its copies on any page.
//!
//! A template is the set of segments inside the picked region. To find copies, one distinctive
//! template segment (the *anchor*, whose length is rarest on the page) is laid over every page
//! segment of the same length, in both directions. Each placement fixes a rotation and a
//! translation, and the rest of the template is then checked against the page's ink: a template
//! segment counts when points sampled along it all lie on page linework. This does not depend on how the
//! CAD exporter grouped lines into paths, and it tolerates a symbol's line being part of a longer
//! line on the page.

use serde::{Deserialize, Serialize};

use crate::{
    Point, Rect, Result, TakeoffError, dist, extract::Page, grid::SegGrid, in_rect,
    point_segment_distance, rect_of,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    /// Segments relative to the template's top-left corner.
    pub segments: Vec<[Point; 2]>,
    pub width: f64,
    pub height: f64,
    /// Total length of the linework, in points.
    pub length: f64,
    /// Whether it is made of faint grey linework ([`crate::Style::faint`]) or of dark. On a
    /// sheet that has both, copies are looked for in linework of the same kind only: a dark
    /// symbol is not found in the background, however alike a bit of it looks. `None` (a
    /// template from before this was recorded) is looked for in all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faint: Option<bool>,
}

/// Which of the linework in a region a template is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// What stands out: where the region holds both dark linework and faint grey linework
    /// ([`crate::Style::faint`]), the faint is background and is left out; where it holds
    /// only one of them, all of it.
    Foremost,
    /// Only the faint linework: a symbol of the background itself (a door, a desk).
    Faint,
}

/// Build a template from the segments that lie wholly inside `rect` on `page`. Lines that merely
/// pass through the region (a conductor running through a symbol) are left out, and so is the
/// faint background behind a symbol drawn dark: a copy elsewhere has other background behind
/// it.
pub fn template_from_region(
    page: &Page,
    rect: Rect,
    name: &str,
    strokes_only: bool,
) -> Result<Template> {
    template_of_tone(page, rect, name, strokes_only, Tone::Foremost)
}

/// [`template_from_region`], saying which linework to take.
pub fn template_of_tone(
    page: &Page,
    rect: Rect,
    name: &str,
    strokes_only: bool,
    tone: Tone,
) -> Result<Template> {
    let rect = [
        rect[0].min(rect[2]),
        rect[1].min(rect[3]),
        rect[0].max(rect[2]),
        rect[1].max(rect[3]),
    ];
    let inside = |s: &crate::Segment| {
        in_rect(s.a, rect, 0.0)
            && in_rect(s.b, rect, 0.0)
            && (!strokes_only || page.style(s).is_some_and(|st| st.stroked()))
    };
    let faint = |s: &crate::Segment| page.style(s).is_some_and(|st| st.faint());
    let want_faint = match tone {
        Tone::Faint => Some(true),
        Tone::Foremost => {
            let (mut dark, mut pale) = (false, false);
            for s in page.segments.iter().filter(|s| inside(s)) {
                if faint(s) {
                    pale = true;
                } else {
                    dark = true;
                }
            }
            (dark && pale).then_some(false)
        }
    };
    let mut seen = std::collections::HashSet::new();
    let mut picked: Vec<[Point; 2]> = Vec::new();
    let mut all_faint = true;
    for s in &page.segments {
        if !inside(s) || want_faint.is_some_and(|w| w != faint(s)) {
            continue;
        }
        all_faint &= faint(s);
        // Lines drawn twice (common in CAD output) count once.
        let q = |p: Point| ((p[0] * 50.0).round() as i64, (p[1] * 50.0).round() as i64);
        let (a, b) = (q(s.a), q(s.b));
        if seen.insert(if a <= b { (a, b) } else { (b, a) }) {
            picked.push([s.a, s.b]);
        }
    }
    let Some(b) = rect_of(picked.iter().flatten().copied()) else {
        return Err(TakeoffError::Invalid(
            "the region contains no linework (is the page a scan, or is the region too tight?)"
                .into(),
        ));
    };
    let segments: Vec<[Point; 2]> = picked
        .iter()
        .map(|s| {
            [
                [s[0][0] - b[0], s[0][1] - b[1]],
                [s[1][0] - b[0], s[1][1] - b[1]],
            ]
        })
        .collect();
    let length = segments.iter().map(|s| dist(s[0], s[1])).sum();
    Ok(Template {
        name: name.to_string(),
        segments,
        width: b[2] - b[0],
        height: b[3] - b[1],
        length,
        faint: Some(all_faint),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rotation {
    /// Copies may be turned to any angle.
    Any,
    /// Copies may be turned by multiples of 90°.
    RightAngles,
    /// Copies have the template's orientation.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchOptions {
    /// How far (points) page ink may be from where the template puts it.
    pub tolerance: f64,
    /// The fraction of the template's linework that must be found (0–1).
    pub min_score: f64,
    pub rotation: Rotation,
    /// Also accept mirror images.
    pub mirror: bool,
    /// Reject hits with more than this much foreign ink inside them, as a fraction of the
    /// template's length. Separates a symbol from a busier symbol that contains it.
    pub max_clutter: Option<f64>,
}

impl Default for MatchOptions {
    fn default() -> Self {
        MatchOptions {
            tolerance: 0.4,
            min_score: 0.9,
            rotation: Rotation::Any,
            mirror: false,
            max_clutter: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Hit {
    pub center: Point,
    /// The hit's bounding box on the page.
    pub rect: Rect,
    /// Rotation relative to the template, degrees clockwise as displayed, in (-180, 180].
    pub angle: f64,
    pub mirrored: bool,
    /// Fraction of the template's linework found.
    pub score: f64,
    /// Foreign ink inside the hit, as a fraction of the template's length.
    pub clutter: f64,
}

/// The template segments a hit found on the page, as placed, with their lengths.
type Ink = Vec<([Point; 2], f64)>;

/// A rigid placement of a template: optional mirror, rotation, translation.
#[derive(Clone, Copy, Debug)]
struct Placement {
    cos: f64,
    sin: f64,
    mirror: bool,
    t: Point,
}

impl Placement {
    /// The placement that carries template points `a`→`p` and `b`→`q`.
    fn from_pair(a: Point, b: Point, p: Point, q: Point, mirror: bool) -> Placement {
        let flip = |v: Point| if mirror { [-v[0], v[1]] } else { v };
        let (a, b) = (flip(a), flip(b));
        let angle = (q[1] - p[1]).atan2(q[0] - p[0]) - (b[1] - a[1]).atan2(b[0] - a[0]);
        let (sin, cos) = angle.sin_cos();
        Placement {
            cos,
            sin,
            mirror,
            t: [
                p[0] - (cos * a[0] - sin * a[1]),
                p[1] - (sin * a[0] + cos * a[1]),
            ],
        }
    }

    fn apply(&self, v: Point) -> Point {
        let x = if self.mirror { -v[0] } else { v[0] };
        [
            self.cos * x - self.sin * v[1] + self.t[0],
            self.sin * x + self.cos * v[1] + self.t[1],
        ]
    }

    fn invert(&self, v: Point) -> Point {
        let (dx, dy) = (v[0] - self.t[0], v[1] - self.t[1]);
        let x = self.cos * dx + self.sin * dy;
        [
            if self.mirror { -x } else { x },
            -self.sin * dx + self.cos * dy,
        ]
    }

    fn degrees(&self) -> f64 {
        self.sin.atan2(self.cos).to_degrees()
    }

    /// The placement turned to `degrees` that puts template point `v` at `at`.
    fn turned(degrees: f64, mirror: bool, v: Point, at: Point) -> Placement {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let x = if mirror { -v[0] } else { v[0] };
        Placement {
            cos,
            sin,
            mirror,
            t: [
                at[0] - (cos * x - sin * v[1]),
                at[1] - (sin * x + cos * v[1]),
            ],
        }
    }
}

/// At most `n` of the items, spread evenly over them.
fn spread<T>(all: &[T], n: usize) -> impl Iterator<Item = &T> {
    let step = all.len().div_ceil(n.max(1)).max(1);
    all.iter().step_by(step)
}

/// The turn, in degrees, that lays a template back on its own lines: 360 for most symbols, 90
/// for a square, 180 for a plain rectangle, and 0 for a round one, which any turn does. A
/// copy of such a symbol is the same copy at each of those turns.
fn symmetry(segs: &[([Point; 2], f64)], middle: Point, tol: f64) -> f64 {
    let onto_itself = |degrees: f64| {
        let turn = Placement::turned(degrees, false, middle, middle);
        spread(segs, 256).all(|(s, _)| {
            let mid = [(s[0][0] + s[1][0]) / 2.0, (s[0][1] + s[1][1]) / 2.0];
            [s[0], mid, s[1]].iter().all(|p| {
                let p = turn.apply(*p);
                segs.iter()
                    .any(|(t, _)| point_segment_distance(p, t[0], t[1]) <= tol)
            })
        })
    };
    // Two turns that share no simple fraction of a circle: lines that survive both are rings.
    if onto_itself(7.3) && onto_itself(31.7) {
        return 0.0;
    }
    (2..=12)
        .rev()
        .map(|n| 360.0 / f64::from(n))
        .find(|turn| onto_itself(*turn))
        .unwrap_or(360.0)
}

/// Some of a page's linework, laid out for matching.
struct Laid {
    grid: SegGrid,
    /// (length, segment id), sorted by length.
    by_length: Vec<(f64, u32)>,
}

/// A page prepared for matching; build once and reuse for every template.
pub struct PageIndex<'a> {
    pub page: &'a Page,
    /// The segments that are looked at: not the ones filtered out, nor a line drawn again.
    used: Vec<bool>,
    /// Which segments are faint grey, and whether the page has both faint and dark linework.
    faint: Vec<bool>,
    mixed: bool,
    /// All the linework, the dark and the faint: each laid out when first asked for.
    inks: [std::sync::OnceLock<Laid>; 3],
}

/// The linework of a page that one template is looked for in.
struct View<'i> {
    page: &'i Page,
    grid: &'i SegGrid,
    by_length: &'i [(f64, u32)],
}

impl<'a> PageIndex<'a> {
    pub fn new(page: &'a Page) -> Self {
        Self::with_filter(page, false)
    }

    /// With `strokes_only`, filled shapes (text outlines, solid hatches) are ignored.
    pub fn with_filter(page: &'a Page, strokes_only: bool) -> Self {
        let limit = (page.width.hypot(page.height) * 4.0).max(1.0);
        let keep = |s: &crate::Segment| {
            s.length() <= limit && (!strokes_only || page.style(s).is_some_and(|st| st.stroked()))
        };
        // Lines drawn twice (common in CAD output) are looked at once: the second is ink
        // where there is ink already.
        let mut seen = std::collections::HashSet::new();
        let used: Vec<bool> = page
            .segments
            .iter()
            .map(|s| {
                let q = |p: Point| ((p[0] * 50.0).round() as i64, (p[1] * 50.0).round() as i64);
                let (a, b) = (q(s.a), q(s.b));
                keep(s) && seen.insert(if a <= b { (a, b) } else { (b, a) })
            })
            .collect();
        let pale: Vec<bool> = page.styles.iter().map(crate::Style::faint).collect();
        let faint: Vec<bool> = page
            .segments
            .iter()
            .map(|s| pale.get(s.style as usize).copied().unwrap_or(false))
            .collect();
        let has = |want: bool| used.iter().zip(&faint).any(|(u, f)| *u && *f == want);
        PageIndex {
            page,
            mixed: has(true) && has(false),
            used,
            faint,
            inks: Default::default(),
        }
    }

    /// The linework a template of that kind is looked for in ([`Template::faint`]).
    fn view(&self, faint: Option<bool>) -> View<'_> {
        let (slot, want) = match faint {
            Some(f) if self.mixed => (1 + usize::from(f), Some(f)),
            _ => (0, None),
        };
        let ink = self.inks[slot].get_or_init(|| {
            let take = |i: usize| self.used[i] && want.is_none_or(|w| self.faint[i] == w);
            // Small cells: matching asks, a great many times, whether there is ink within a
            // fraction of a point of a place, and on a busy sheet a big cell holds a lot.
            let mut at = 0;
            let grid = SegGrid::build(&self.page.segments, 1.5, |_| {
                at += 1;
                take(at - 1)
            });
            let mut by_length: Vec<(f64, u32)> = self
                .page
                .segments
                .iter()
                .enumerate()
                .filter(|(i, _)| take(*i))
                .map(|(i, s)| (s.length(), i as u32))
                .collect();
            by_length.sort_by(|a, b| a.0.total_cmp(&b.0));
            Laid { grid, by_length }
        });
        View {
            page: self.page,
            grid: &ink.grid,
            by_length: &ink.by_length,
        }
    }
}

impl View<'_> {
    fn with_length(&self, length: f64, tolerance: f64) -> &[(f64, u32)] {
        let lo = self
            .by_length
            .partition_point(|(l, _)| *l < length - tolerance);
        let hi = self
            .by_length
            .partition_point(|(l, _)| *l <= length + tolerance);
        self.by_length.get(lo..hi).unwrap_or(&[])
    }

    /// The closest point of page linework to `p`, within `radius`.
    fn closest(&self, p: Point, radius: f64) -> Option<Point> {
        let mut best: Option<(f64, Point)> = None;
        self.grid.near(p, radius, |i| {
            let Some(s) = self.page.segments.get(i as usize) else {
                return;
            };
            let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > f64::EPSILON {
                (((p[0] - s.a[0]) * dx + (p[1] - s.a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let c = [s.a[0] + t * dx, s.a[1] + t * dy];
            let d = dist(p, c);
            if d <= radius && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, c));
            }
        });
        best.map(|(_, c)| c)
    }

    fn inked(&self, p: Point, tolerance: f64) -> bool {
        let mut found = false;
        self.grid.near(p, tolerance, |i| {
            if !found
                && let Some(s) = self.page.segments.get(i as usize)
                && point_segment_distance(p, s.a, s.b) <= tolerance
            {
                found = true;
            }
        });
        found
    }
}

fn angle_allowed(degrees: f64, rotation: Rotation) -> bool {
    let off = |step: f64| {
        let r = degrees.rem_euclid(step);
        r.min(step - r)
    };
    match rotation {
        Rotation::Any => true,
        Rotation::RightAngles => off(90.0) < 1.0,
        Rotation::None => off(360.0) < 1.0,
    }
}

/// Find copies of `template` on a page.
pub fn find(index: &PageIndex, template: &Template, options: &MatchOptions) -> Vec<Hit> {
    let tol = if options.tolerance.is_finite() && options.tolerance > 0.0 {
        options.tolerance
    } else {
        0.4
    };
    let min_score = options.min_score.clamp(0.05, 1.0);
    if template.segments.is_empty() || template.length <= 0.0 {
        return Vec::new();
    }
    let index = &index.view(template.faint);
    // Longest first, so a wrong placement is rejected after few checks.
    let mut segs: Vec<([Point; 2], f64)> = template
        .segments
        .iter()
        .map(|s| (*s, dist(s[0], s[1])))
        .collect();
    segs.sort_by(|a, b| b.1.total_cmp(&a.1));
    // A copy's line is as long as the template's, give or take how it was rounded on its way
    // into the PDF. The allowance grows with the line and with the tolerance asked for, but
    // stays a small part of a short line: a symbol drawn with short strokes (the chords of a
    // circle) must not be tried on every short line of the sheet.
    let len_tol = |len: f64| (tol * 2.0).min((len * 0.05).max(tol * 0.25));
    // Anchors: segments whose length is rarest on this page; among equals the longest, because
    // a longer anchor fixes the rotation more precisely. Very short segments are poor anchors
    // unless there is nothing else. A copy may be missing some linework, so anchors are added
    // until they outweigh what a hit may miss: every acceptable copy then has at least one.
    let allowed_miss = template.length * (1.0 - min_score) + 1e-9;
    let floor = (tol * 6.0).min(segs.first().map_or(0.0, |s| s.1) * 0.5);
    let mut ranked: Vec<([Point; 2], f64, usize)> = segs
        .iter()
        .filter(|s| s.1 >= floor)
        .map(|s| (s.0, s.1, index.with_length(s.1, len_tol(s.1)).len()))
        .collect();
    ranked.sort_by(|a, b| a.2.cmp(&b.2).then(b.1.total_cmp(&a.1)));
    let mut anchors: Vec<([Point; 2], f64)> = Vec::new();
    let mut weight = 0.0;
    for (s, len, _) in ranked {
        // Same-length anchors reach the same page segments; they still give new placements.
        anchors.push((s, len));
        weight += len;
        if (weight > allowed_miss && anchors.len() >= 4) || anchors.len() >= 16 {
            break;
        }
    }
    let corners = [
        [0.0, 0.0],
        [template.width, 0.0],
        [template.width, template.height],
        [0.0, template.height],
    ];
    let mut found: Vec<(Hit, Ink)> = Vec::new();
    let mut tried = std::collections::HashSet::new();
    // Where copies have been found, by cell: a copy is reached again from every anchor and
    // from each of its lines, and is not worked out again.
    let reach = tol * 3.0;
    let cell_of = |c: Point| {
        let q = |v: f64| (v / reach).floor().clamp(-1e12, 1e12) as i64;
        (q(c[0]), q(c[1]))
    };
    let mut placed: std::collections::HashMap<(i64, i64), Vec<(Point, f64, bool)>> =
        std::collections::HashMap::new();
    let middle = [template.width / 2.0, template.height / 2.0];
    let period = symmetry(&segs, middle, tol);
    // Whether two turns of the symbol about its middle put the same lines in the same places.
    let same_turn = |a: f64, b: f64| {
        period == 0.0 || {
            let off = (a - b).rem_euclid(period);
            off.min(period - off) < 0.5
        }
    };
    // A big symbol is tried for fit on some of its lines before all of them are checked.
    let probe: Vec<&([Point; 2], f64)> = spread(&segs, 64).collect();
    let probe_miss = probe.iter().map(|s| s.1).sum::<f64>() * (1.0 - min_score) * 2.0 + 1e-9;
    let targets = anchors.iter().flat_map(|anchor| {
        index
            .with_length(anchor.1, len_tol(anchor.1))
            .iter()
            .map(move |(_, id)| (anchor, *id))
    });
    for (anchor, id) in targets {
        let Some(target) = index.page.segments.get(id as usize) else {
            continue;
        };
        for (p, q) in [(target.a, target.b), (target.b, target.a)] {
            for mirror in [false, true] {
                if mirror && !options.mirror {
                    continue;
                }
                let mut place = Placement::from_pair(anchor.0[0], anchor.0[1], p, q, mirror);
                if !angle_allowed(place.degrees(), options.rotation) {
                    continue;
                }
                let rough = place.apply(middle);
                let (cx, cy) = cell_of(rough);
                let degrees = place.degrees();
                let known = (-1..=1).any(|dx| {
                    (-1..=1).any(|dy| {
                        placed.get(&(cx + dx, cy + dy)).is_some_and(|there| {
                            there.iter().any(|(c, a, m)| {
                                *m == mirror && dist(*c, rough) <= reach && same_turn(*a, degrees)
                            })
                        })
                    })
                });
                if known {
                    continue;
                }
                // A short anchor places the template only roughly. Slide it onto the ink: the
                // average pull from each segment's middle to the nearest linework. Longest
                // lines first: a placement with too much of the symbol nowhere near any ink
                // is given up at once.
                let (mut pull, mut pulled, mut adrift) = ([0.0, 0.0], 0usize, 0.0);
                for (s, len) in &probe {
                    let mid = place.apply([(s[0][0] + s[1][0]) / 2.0, (s[0][1] + s[1][1]) / 2.0]);
                    if let Some(c) = index.closest(mid, reach) {
                        pull = [pull[0] + c[0] - mid[0], pull[1] + c[1] - mid[1]];
                        pulled += 1;
                    } else {
                        adrift += len;
                        if adrift > probe_miss {
                            break;
                        }
                    }
                }
                // Too little ink nearby to be a copy at all.
                if adrift > probe_miss || (pulled as f64) < probe.len() as f64 * min_score * 0.5 {
                    continue;
                }
                place.t = [
                    place.t[0] + pull[0] / pulled as f64,
                    place.t[1] + pull[1] / pulled as f64,
                ];
                // Each copy is reached from several anchors and page segments; check a
                // placement once.
                let center = place.apply(middle);
                let cell = |v: f64| (v / tol).round().clamp(-1e12, 1e12) as i64;
                if !tried.insert((
                    cell(center[0]),
                    cell(center[1]),
                    place.degrees().round() as i64,
                    mirror,
                )) {
                    continue;
                }
                let mut missed = 0.0;
                let mut ink: Ink = Vec::with_capacity(segs.len());
                for (s, len) in &segs {
                    let (a, b) = (place.apply(s[0]), place.apply(s[1]));
                    // Sampled along its length: two ends and a middle can all sit on other
                    // lines (a diagonal's ends on a box, its middle on the opposite diagonal).
                    let steps = ((len / (tol * 4.0)).ceil() as usize).clamp(2, 16);
                    let on_ink = (0..=steps).all(|i| {
                        let t = i as f64 / steps as f64;
                        index.inked([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], tol)
                    });
                    if on_ink {
                        ink.push(([a, b], *len));
                    } else {
                        missed += len;
                        if missed > allowed_miss {
                            break;
                        }
                    }
                }
                if missed > allowed_miss {
                    continue;
                }
                // Of the turns that are the same copy, the one nearest upright is reported.
                let upright = if period == 0.0 {
                    0.0
                } else {
                    let d = place.degrees().rem_euclid(period);
                    if d > period / 2.0 { d - period } else { d }
                };
                if (upright - place.degrees()).abs() > 1e-6 {
                    place = Placement::turned(upright, mirror, middle, center);
                }
                let Some(rect) = rect_of(corners.iter().map(|c| place.apply(*c))) else {
                    continue;
                };
                let clutter = clutter(index, template, &place, rect, tol);
                if options.max_clutter.is_some_and(|m| clutter > m) {
                    continue;
                }
                let hit = Hit {
                    center,
                    rect,
                    angle: place.degrees(),
                    mirrored: mirror,
                    score: 1.0 - missed / template.length,
                    clutter,
                };
                placed
                    .entry(cell_of(center))
                    .or_default()
                    .push((center, hit.angle, mirror));
                found.push((hit, ink));
            }
        }
    }
    // The same copy is found in several ways: a symmetric symbol matches itself turned, and a
    // partial match can sit askew on a full one. Best first, a hit is dropped when most of the
    // ink it explains is already explained by a hit that was kept.
    found.sort_by(|(a, _), (b, _)| {
        b.score
            .total_cmp(&a.score)
            .then(a.clutter.total_cmp(&b.clutter))
            .then(a.angle.abs().total_cmp(&b.angle.abs()))
    });
    let reach = template.width.hypot(template.height) + tol;
    let mut kept_ink: Vec<(Hit, Ink)> = Vec::new();
    for (hit, ink) in found {
        // Some of a big symbol's lines stand for all of them here.
        let total: f64 = spread(&ink, 96).map(|i| i.1).sum();
        let duplicate = kept_ink
            .iter()
            .filter(|(k, _)| dist(k.center, hit.center) <= reach)
            .any(|(_, theirs)| {
                let shared: f64 = spread(&ink, 96)
                    .filter(|(s, _)| {
                        let mid = [(s[0][0] + s[1][0]) / 2.0, (s[0][1] + s[1][1]) / 2.0];
                        theirs
                            .iter()
                            .any(|(t, _)| point_segment_distance(mid, t[0], t[1]) <= tol * 2.0)
                    })
                    .map(|i| i.1)
                    .sum();
                shared > total * 0.5
            });
        if !duplicate {
            kept_ink.push((hit, ink));
        }
    }
    let mut kept: Vec<Hit> = kept_ink.into_iter().map(|(h, _)| h).collect();
    // Reading order: top to bottom in bands, then left to right.
    let band = template.height.max(template.width).max(1.0);
    kept.sort_by(|a, b| {
        ((a.center[1] / band).floor(), a.center[0])
            .partial_cmp(&((b.center[1] / band).floor(), b.center[0]))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    kept
}

/// Length of page ink lying wholly inside the hit that the template doesn't account for, as a
/// fraction of the template's length.
fn clutter(index: &View, template: &Template, place: &Placement, rect: Rect, tol: f64) -> f64 {
    let mut ids: Vec<u32> = Vec::new();
    index.grid.in_rect(rect, |i| ids.push(i));
    ids.sort_unstable();
    ids.dedup();
    let near = tol * 2.0;
    let mut foreign = 0.0;
    for i in ids {
        let Some(s) = index.page.segments.get(i as usize) else {
            continue;
        };
        if !in_rect(s.a, rect, tol) || !in_rect(s.b, rect, tol) {
            continue;
        }
        let m = place.invert(s.mid());
        // Inside the (possibly rotated) template box, not just its bounding box.
        if !in_rect(m, [0.0, 0.0, template.width, template.height], tol) {
            continue;
        }
        if !template
            .segments
            .iter()
            .any(|t| point_segment_distance(m, t[0], t[1]) <= near)
        {
            foreign += s.length();
        }
    }
    foreign / template.length
}
