//! The saved takeoff: the sheets of a drawing set, each sheet's scale, and the items being taken
//! off. A count item holds the symbol hits the matcher found plus manual corrections; a length
//! item holds measured runs, drawn by hand or traced from the linework.
//!
//! Everything is stored by position on the sheet (display space, points), never by segment
//! number, so a job stays valid when the engine changes. Manual corrections survive a re-count:
//! an excluded hit stays excluded and an added mark stays added.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    Point, Rect, Result, TakeoffError, dist, point_segment_distance,
    scale::{Scale, Unit, parse_length},
    symbol::{Hit, MatchOptions, Rotation, Template},
};

pub const VERSION: u32 = 1;

/// Colours handed to new items in turn; chosen to stand out on black-and-white drawings.
pub const PALETTE: [[u8; 3]; 8] = [
    [230, 57, 70],
    [29, 132, 229],
    [46, 160, 67],
    [245, 130, 32],
    [150, 80, 220],
    [0, 168, 168],
    [214, 51, 132],
    [140, 110, 20],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ScaleSource {
    /// Typed in, as on the title block: `1/8in=1ft`.
    Typed { text: String },
    /// Two points clicked on the sheet and the real distance between them.
    Calibrated { a: Point, b: Point, length: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetScale {
    /// One point on the sheet is this many metres.
    pub meters_per_point: f64,
    pub source: ScaleSource,
}

impl SheetScale {
    /// `1/8in=1ft` or `1:100`, as the user would read it.
    pub fn label(&self) -> String {
        match &self.source {
            ScaleSource::Typed { text } => text.clone(),
            ScaleSource::Calibrated { length, .. } => format!("calibrated ({length})"),
        }
    }
}

/// One page of one PDF.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub id: u64,
    pub file: PathBuf,
    /// Zero-based page number in `file`.
    pub page: usize,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<SheetScale>,
    /// The zone everything on this sheet belongs to unless a zone region says otherwise:
    /// a floor, a building, a phase.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zone: String,
    /// The drawing this sheet showed before it was replaced with a revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Source>,
}

/// A page of a PDF.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub file: PathBuf,
    pub page: usize,
}

/// What a region drawn on a sheet is for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RegionKind {
    /// What is inside belongs to this zone in the breakdown.
    Zone { name: String },
    /// Symbols found inside are not counted: the legend, a detail drawn twice.
    Exclude,
    /// Symbols found outside every such region of the sheet are not counted.
    Only,
}

/// A rectangle drawn on a sheet that says how what is inside is counted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub id: u64,
    pub sheet: u64,
    pub rect: Rect,
    #[serde(flatten)]
    pub kind: RegionKind,
}

/// Text a count item looks for instead of a symbol: a tag such as `LP-1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextQuery {
    pub text: String,
    /// Don't count it inside a longer word or number: `52` is not found in `152`.
    #[serde(default = "yes")]
    pub whole_word: bool,
}

fn yes() -> bool {
    true
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The symbol a count item looks for, and how it was picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    /// The sheet and region it was picked from.
    pub sheet: u64,
    pub rect: Rect,
    pub template: Template,
    pub tolerance: f64,
    pub min_score: f64,
    pub rotation: Rotation,
    pub mirror: bool,
    pub strokes_only: bool,
    /// Leave out copies with this much other linework inside them (as a fraction of the
    /// symbol's own): tells a plain symbol from a busier one that contains it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_clutter: Option<f64>,
}

impl Symbol {
    pub fn options(&self) -> MatchOptions {
        MatchOptions {
            tolerance: self.tolerance,
            min_score: self.min_score,
            rotation: self.rotation,
            mirror: self.mirror,
            max_clutter: self.max_clutter,
        }
    }
}

/// One counted symbol on a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: u64,
    pub sheet: u64,
    pub at: Point,
    /// The mark's box: the matched symbol's, or for a mark added by hand a box the size of the
    /// item's symbol. Hand marks of an item without a symbol have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<Rect>,
    /// Found by the matcher (`true`) or added by hand.
    pub auto: bool,
    /// A found hit the user said not to count. Kept so a re-count doesn't bring it back.
    #[serde(default)]
    pub excluded: bool,
}

impl Mark {
    pub fn counted(&self) -> bool {
        !self.excluded
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CountItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Symbol>,
    /// Text to count instead of a symbol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextQuery>,
    #[serde(default)]
    pub marks: Vec<Mark>,
}

/// One measured run on a sheet: one or more polylines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub id: u64,
    pub sheet: u64,
    /// What this measurement is ("Feeder to MCC-1"); empty when it has no name of its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub paths: Vec<Vec<Point>>,
    /// Traced from the drawing's linework (`true`) or drawn by hand.
    #[serde(default)]
    pub traced: bool,
}

/// Total length of polylines, in points.
pub fn path_length(paths: &[Vec<Point>]) -> f64 {
    paths
        .iter()
        .flat_map(|p| p.windows(2))
        .map(|w| dist(w[0], w[1]))
        .sum()
}

impl Run {
    pub fn length(&self) -> f64 {
        path_length(&self.paths)
    }

    /// Distance from `at` to the run's linework.
    pub fn distance(&self, at: Point) -> f64 {
        self.paths
            .iter()
            .flat_map(|p| p.windows(2))
            .map(|w| point_segment_distance(at, w[0], w[1]))
            .fold(f64::INFINITY, f64::min)
    }
}

/// Runs of one size or type, and what turns their measured length into a length to order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LengthItem {
    #[serde(default)]
    pub runs: Vec<Run>,
    /// How many times the run is pulled or laid: conductors in a conduit, passes of a cable.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub multiplier: f64,
    /// Extra to order for cuts and scrap, in percent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub waste: f64,
    /// A drop or riser: length that is not on the plan, added per run and per counted symbol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<Depth>,
    /// Drops added for each run: 2 is one at each end.
    #[serde(default)]
    pub drops_per_run: u32,
    /// A count item each of whose counted symbols adds one more drop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_for: Option<u64>,
}

impl Default for LengthItem {
    fn default() -> Self {
        LengthItem {
            runs: Vec::new(),
            multiplier: 1.0,
            waste: 0.0,
            drop: None,
            drops_per_run: 0,
            drop_for: None,
        }
    }
}

impl LengthItem {
    /// Whether the length to order differs from the length measured.
    pub fn has_extras(&self) -> bool {
        self.multiplier != 1.0
            || self.waste != 0.0
            || (self.drop.as_ref().is_some_and(|d| d.meters > 0.0)
                && (self.drops_per_run > 0 || self.drop_for.is_some()))
    }
}

/// The outline of a measured area, in points on the sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outline {
    Circle {
        center: Point,
        radius: f64,
    },
    /// A rectangle with its sides along the sheet's. A square is one with equal sides.
    Rect {
        rect: Rect,
    },
    /// Any shape, clicked corner by corner. The last corner joins the first.
    Polygon {
        points: Vec<Point>,
    },
}

/// A closed polygon's corners paired with the next one round.
fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| (*a, *b))
}

impl Outline {
    /// Area in square points.
    pub fn area(&self) -> f64 {
        match self {
            Outline::Circle { radius, .. } => std::f64::consts::PI * radius * radius,
            Outline::Rect { rect } => (rect[2] - rect[0]) * (rect[3] - rect[1]),
            Outline::Polygon { points } => {
                let twice: f64 = edges(points).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
                twice.abs() / 2.0
            }
        }
    }

    /// The length of the outline, in points.
    pub fn perimeter(&self) -> f64 {
        match self {
            Outline::Circle { radius, .. } => 2.0 * std::f64::consts::PI * radius,
            Outline::Rect { rect } => 2.0 * ((rect[2] - rect[0]) + (rect[3] - rect[1])),
            Outline::Polygon { points } => edges(points).map(|(a, b)| dist(a, b)).sum(),
        }
    }

    /// The box around the outline.
    pub fn bounds(&self) -> Rect {
        match self {
            Outline::Circle { center, radius } => [
                center[0] - radius,
                center[1] - radius,
                center[0] + radius,
                center[1] + radius,
            ],
            Outline::Rect { rect } => *rect,
            Outline::Polygon { points } => {
                crate::rect_of(points.iter().copied()).unwrap_or([0.0; 4])
            }
        }
    }

    /// A point to label the outline at: its middle.
    pub fn center(&self) -> Point {
        match self {
            Outline::Circle { center, .. } => *center,
            Outline::Rect { rect } => [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
            Outline::Polygon { points } => {
                // The centroid, which for an L-shaped room can fall outside it; the middle of
                // the box then does no better, so it is used as it is.
                let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
                for (p, q) in edges(points) {
                    let w = p[0] * q[1] - q[0] * p[1];
                    a += w;
                    cx += (p[0] + q[0]) * w;
                    cy += (p[1] + q[1]) * w;
                }
                if a.abs() > 1e-9 {
                    [cx / (3.0 * a), cy / (3.0 * a)]
                } else {
                    let b = self.bounds();
                    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
                }
            }
        }
    }

    /// Whether `at` is inside the outline, or within `eps` of it.
    pub fn contains(&self, at: Point, eps: f64) -> bool {
        match self {
            Outline::Circle { center, radius } => dist(*center, at) <= radius + eps,
            Outline::Rect { rect } => crate::in_rect(at, *rect, eps),
            Outline::Polygon { points } => {
                let mut inside = false;
                for (a, b) in edges(points) {
                    if point_segment_distance(at, a, b) <= eps {
                        return true;
                    }
                    if (a[1] > at[1]) != (b[1] > at[1])
                        && at[0] < a[0] + (at[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                    {
                        inside = !inside;
                    }
                }
                inside
            }
        }
    }

    /// Whether a polygon's sides cross one another: its area would then be meaningless. Only
    /// checked for polygons a person could have clicked.
    pub fn crosses_itself(&self) -> bool {
        let Outline::Polygon { points } = self else {
            return false;
        };
        let n = points.len();
        if !(4..=2000).contains(&n) {
            return false;
        }
        let side = |a: Point, b: Point, c: Point| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            // Sides that share a corner touch there and are not checked.
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let (c, d) = (points[j], points[(j + 1) % n]);
                if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
                    return true;
                }
            }
        }
        false
    }

    /// Points round the outline, for checking that it lies inside another.
    fn rim(&self) -> Vec<Point> {
        match self {
            Outline::Circle { center, radius } => (0..24)
                .map(|i| {
                    let a = f64::from(i) * std::f64::consts::TAU / 24.0;
                    [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
                })
                .collect(),
            Outline::Rect { rect } => vec![
                [rect[0], rect[1]],
                [rect[2], rect[1]],
                [rect[2], rect[3]],
                [rect[0], rect[3]],
            ],
            Outline::Polygon { points } => edges(points)
                .flat_map(|(a, b)| [a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]])
                .collect(),
        }
    }

    fn valid(&self) -> bool {
        let finite = match self {
            Outline::Circle { center, radius } => valid_point(*center) && radius.is_finite(),
            Outline::Rect { rect } => rect.iter().all(|v| v.is_finite()),
            Outline::Polygon { points } => {
                points.len() >= 3
                    && points.len() <= 10_000
                    && points.iter().all(|p| valid_point(*p))
                    && !self.crosses_itself()
            }
        };
        finite && self.area() > 0.0 && self.area().is_finite()
    }
}

/// A height or depth: as typed, and in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Depth {
    pub text: String,
    pub meters: f64,
}

/// One measured area on a sheet. With a depth it is a volume.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub id: u64,
    pub sheet: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub outline: Outline,
    /// Cut-outs: openings, columns, islands. Their area is taken off the outline's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Outline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Depth>,
}

impl Shape {
    /// The outline's area less its cut-outs, in square points.
    pub fn area(&self) -> f64 {
        let holes: f64 = self.holes.iter().map(Outline::area).sum();
        (self.outline.area() - holes).max(0.0)
    }

    /// Whether `at` is in the shape: inside the outline and not in a cut-out.
    pub fn contains(&self, at: Point, eps: f64) -> bool {
        self.outline.contains(at, eps) && !self.holes.iter().any(|h| h.contains(at, -eps))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AreaItem {
    #[serde(default)]
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Count(CountItem),
    Length(LengthItem),
    /// Areas: slabs, pads, floor finishes.
    Area(AreaItem),
    /// Areas with a height or depth each: concrete, excavation, tanks.
    Volume(AreaItem),
}

/// What an item measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Count,
    Length,
    Area,
    Volume,
}

/// Something being taken off: "Duplex receptacle", "3/4 in EMT".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub color: [u8; 3],
    /// Not drawn on the sheets. It is still counted and reported.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The group it is listed under ("Lighting", "Fire alarm"); empty for none. Only how the
    /// list is laid out: quantities are the same whatever group an item is in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The item's code in an estimating program's database (its part or item number), for
    /// exports that program imports; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    pub kind: ItemKind,
}

impl Item {
    pub fn is_count(&self) -> bool {
        matches!(self.kind, ItemKind::Count(_))
    }

    pub fn count(&self) -> Option<&CountItem> {
        match &self.kind {
            ItemKind::Count(c) => Some(c),
            _ => None,
        }
    }

    pub fn length(&self) -> Option<&LengthItem> {
        match &self.kind {
            ItemKind::Length(l) => Some(l),
            _ => None,
        }
    }

    pub fn what(&self) -> Kind {
        match &self.kind {
            ItemKind::Count(_) => Kind::Count,
            ItemKind::Length(_) => Kind::Length,
            ItemKind::Area(_) => Kind::Area,
            ItemKind::Volume(_) => Kind::Volume,
        }
    }

    /// The shapes of an area or volume item.
    pub fn shapes(&self) -> Option<&[Shape]> {
        match &self.kind {
            ItemKind::Area(a) | ItemKind::Volume(a) => Some(&a.shapes),
            _ => None,
        }
    }
}

/// What a click on a count item's sheet did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkEdit {
    /// A manual mark was added.
    Added,
    /// A manual mark was removed.
    Removed,
    /// A found hit is no longer counted.
    Excluded,
    /// An excluded hit is counted again.
    Restored,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CountRow {
    pub item: u64,
    pub sheet: u64,
    /// Hits the matcher found that are still counted.
    pub found: usize,
    /// Marks added by hand.
    pub added: usize,
    /// Found hits the user excluded.
    pub excluded: usize,
    /// Found hits not counted because of where they are: in a "don't count here" region, or
    /// outside the sheet's "count only here" regions.
    pub outside: usize,
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LengthRow {
    pub item: u64,
    pub sheet: u64,
    pub runs: usize,
    /// Length on the sheet, in points.
    pub points: f64,
    /// Real length in the job's unit; `None` while the sheet has no scale.
    pub length: Option<f64>,
    /// The length to order: with drops, the multiplier and waste. The same as `length` for an
    /// item that has none of them.
    pub order: Option<f64>,
}

/// An area or volume item's shapes on one sheet.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AreaRow {
    pub item: u64,
    pub sheet: u64,
    pub shapes: usize,
    /// Area on the sheet, in square points.
    pub points2: f64,
    /// The length of the shapes' outlines (cut-outs not included), in points.
    pub around: f64,
    /// That length for real, in the job's unit; `None` while the sheet has no scale.
    pub perimeter: Option<f64>,
    /// `true` for a volume item: `quantity` is then cubic, not square.
    pub volume: bool,
    /// Real area or volume in the job's unit squared or cubed; `None` while the sheet has no
    /// scale.
    pub quantity: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub unit: Option<Unit>,
    pub counts: Vec<CountRow>,
    pub lengths: Vec<LengthRow>,
    pub areas: Vec<AreaRow>,
    /// The same quantities by zone, when the job has zones. An item's rows add up to its total.
    pub zones: Vec<ZoneRow>,
}

/// An item's quantity in one zone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ZoneRow {
    pub item: u64,
    /// The zone's name; empty for what is in no zone.
    pub zone: String,
    pub kind: Kind,
    /// A count, a length to order, an area or a volume, in the job's unit. What is on sheets
    /// without a scale is not in it.
    pub quantity: f64,
    /// Measurements on sheets without a scale, left out of `quantity`.
    pub unscaled: usize,
}

impl Summary {
    /// The counted total of an item over all sheets.
    pub fn count_total(&self, item: u64) -> usize {
        self.counts
            .iter()
            .filter(|r| r.item == item)
            .map(|r| r.total)
            .sum()
    }

    /// An item's real area or volume over the sheets that have a scale, and how many of its
    /// sheets don't.
    pub fn area_total(&self, item: u64) -> (f64, usize) {
        let rows = self.areas.iter().filter(|r| r.item == item);
        rows.fold((0.0, 0), |(sum, missing), r| match r.quantity {
            Some(v) => (sum + v, missing),
            None => (sum, missing + 1),
        })
    }

    /// An item's length to order over the sheets that have a scale.
    pub fn order_total(&self, item: u64) -> f64 {
        let rows = self.lengths.iter().filter(|r| r.item == item);
        rows.filter_map(|r| r.order).sum()
    }

    /// The real length of an area item's outlines over the sheets that have a scale.
    pub fn perimeter_total(&self, item: u64) -> f64 {
        let rows = self.areas.iter().filter(|r| r.item == item);
        rows.filter_map(|r| r.perimeter).sum()
    }

    /// An item's real length over the sheets that have a scale, and how many of its sheets
    /// don't (their runs are not in the total).
    pub fn length_total(&self, item: u64) -> (f64, usize) {
        let rows = self.lengths.iter().filter(|r| r.item == item);
        rows.fold((0.0, 0), |(sum, missing), r| match r.length {
            Some(v) => (sum + v, missing),
            None => (sum, missing + 1),
        })
    }
}

/// A CSV field: quoted when needed, and never starting a spreadsheet formula.
pub fn csv_field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn valid_point(p: Point) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

/// What the list of items is laid out by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    /// One list, in the order the items were made.
    #[default]
    Nothing,
    /// The group each item was put in ("Lighting").
    Group,
    /// Counts, lengths, areas, volumes.
    Kind,
    /// The sheets, each with what is taken off on it and how much.
    Sheet,
}

impl GroupBy {
    pub const ALL: [GroupBy; 4] = [
        GroupBy::Nothing,
        GroupBy::Group,
        GroupBy::Kind,
        GroupBy::Sheet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::Nothing => "No grouping",
            GroupBy::Group => "By group",
            GroupBy::Kind => "By kind",
            GroupBy::Sheet => "By sheet",
        }
    }
}

/// How the list of items was last shown: what was filtered out of it and how it was grouped.
/// Kept with the takeoff so it opens as it was left. It changes nothing that is counted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListLayout {
    /// Only items whose name or group has this in it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filter: String,
    /// Only items of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Only items with something on the sheet on screen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_sheet: bool,
    #[serde(default)]
    pub group_by: GroupBy,
}

impl ListLayout {
    fn is_plain(&self) -> bool {
        *self == ListLayout::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub version: u32,
    /// The unit lengths are reported in.
    pub unit: Unit,
    #[serde(default)]
    pub sheets: Vec<Sheet>,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Zones and count limits drawn on the sheets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<Region>,
    /// How the list of items was shown when the takeoff was saved.
    #[serde(default, skip_serializing_if = "ListLayout::is_plain")]
    pub list: ListLayout,
    #[serde(default)]
    next_id: u64,
}

impl Default for Job {
    fn default() -> Self {
        Job {
            version: VERSION,
            unit: Unit::Ft,
            sheets: Vec::new(),
            items: Vec::new(),
            regions: Vec::new(),
            list: ListLayout::default(),
            next_id: 1,
        }
    }
}

impl Job {
    pub fn new() -> Self {
        Self::default()
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    // ---- sheets ----

    /// Add a page of a PDF as a sheet; adding the same page again returns the existing sheet.
    pub fn add_sheet(&mut self, file: &Path, page: usize, name: &str) -> u64 {
        if let Some(s) = self
            .sheets
            .iter()
            .find(|s| s.file == file && s.page == page)
        {
            return s.id;
        }
        let id = self.id();
        self.sheets.push(Sheet {
            id,
            file: file.to_path_buf(),
            page,
            name: name.to_string(),
            scale: None,
            zone: String::new(),
            previous: None,
        });
        id
    }

    pub fn sheet(&self, id: u64) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.id == id)
    }

    /// Remove a sheet and everything taken off it.
    /// Rename a sheet (for example to its drawing number). A name can't be empty.
    pub fn rename_sheet(&mut self, id: u64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TakeoffError::Invalid("a name can't be empty".into()));
        }
        self.sheets
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| TakeoffError::Invalid("no such sheet".into()))?
            .name = name.to_string();
        Ok(())
    }

    pub fn remove_sheet(&mut self, id: u64) {
        self.sheets.retain(|s| s.id != id);
        self.regions.retain(|r| r.sheet != id);
        for item in &mut self.items {
            match &mut item.kind {
                ItemKind::Count(c) => c.marks.retain(|m| m.sheet != id),
                ItemKind::Length(l) => l.runs.retain(|r| r.sheet != id),
                ItemKind::Area(a) | ItemKind::Volume(a) => a.shapes.retain(|s| s.sheet != id),
            }
        }
    }

    /// Show a revised drawing in place of a sheet's. Everything taken off the sheet stays where
    /// it is; the drawing it replaces is remembered so the two can be compared.
    pub fn revise_sheet(&mut self, id: u64, file: &Path, page: usize) -> Result<()> {
        if self
            .sheets
            .iter()
            .any(|s| s.id != id && s.file == file && s.page == page)
        {
            return Err(TakeoffError::Invalid(
                "that page is already another sheet of this takeoff".into(),
            ));
        }
        let s = self
            .sheets
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| TakeoffError::Invalid("no such sheet".into()))?;
        if s.file == file && s.page == page {
            return Err(TakeoffError::Invalid(
                "that is the drawing the sheet already shows".into(),
            ));
        }
        s.previous = Some(Source {
            file: std::mem::replace(&mut s.file, file.to_path_buf()),
            page: std::mem::replace(&mut s.page, page),
        });
        Ok(())
    }

    // ---- zones and count regions ----

    /// Put a whole sheet in a zone ("Level 2"), or in none with an empty name.
    pub fn set_sheet_zone(&mut self, id: u64, zone: &str) -> Result<()> {
        self.sheets
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| TakeoffError::Invalid("no such sheet".into()))?
            .zone = zone.trim().to_string();
        Ok(())
    }

    /// Draw a region on a sheet.
    pub fn add_region(&mut self, sheet: u64, rect: Rect, kind: RegionKind) -> Result<u64> {
        if self.sheet(sheet).is_none() {
            return Err(TakeoffError::Invalid("no such sheet".into()));
        }
        let rect = [
            rect[0].min(rect[2]),
            rect[1].min(rect[3]),
            rect[0].max(rect[2]),
            rect[1].max(rect[3]),
        ];
        if !rect.iter().all(|v| v.is_finite()) || rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0
        {
            return Err(TakeoffError::Invalid("the region is too small".into()));
        }
        let kind = match kind {
            RegionKind::Zone { name } if name.trim().is_empty() => {
                return Err(TakeoffError::Invalid("a zone needs a name".into()));
            }
            RegionKind::Zone { name } => RegionKind::Zone {
                name: name.trim().to_string(),
            },
            other => other,
        };
        let id = self.id();
        self.regions.push(Region {
            id,
            sheet,
            rect,
            kind,
        });
        Ok(id)
    }

    pub fn remove_region(&mut self, id: u64) -> bool {
        let before = self.regions.len();
        self.regions.retain(|r| r.id != id);
        self.regions.len() != before
    }

    /// The smallest region on `sheet` that `at` is in.
    pub fn region_at(&self, sheet: u64, at: Point) -> Option<&Region> {
        let area = |r: &Region| (r.rect[2] - r.rect[0]) * (r.rect[3] - r.rect[1]);
        self.regions
            .iter()
            .filter(|r| r.sheet == sheet && crate::in_rect(at, r.rect, 0.0))
            .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    /// The zone a point on a sheet is in: the smallest zone region around it, else the
    /// sheet's zone, else none (an empty name).
    pub fn zone_at(&self, sheet: u64, at: Point) -> &str {
        let area = |r: &Region| (r.rect[2] - r.rect[0]) * (r.rect[3] - r.rect[1]);
        let region = self
            .regions
            .iter()
            .filter(|r| r.sheet == sheet && crate::in_rect(at, r.rect, 0.0))
            .filter_map(|r| match &r.kind {
                RegionKind::Zone { name } => Some((area(r), name.as_str())),
                _ => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match region {
            Some((_, name)) => name,
            None => self.sheet(sheet).map_or("", |s| s.zone.as_str()),
        }
    }

    /// Every zone name in use, in alphabetical order.
    pub fn zone_names(&self) -> Vec<String> {
        let regions = self.regions.iter().filter_map(|r| match &r.kind {
            RegionKind::Zone { name } => Some(name.clone()),
            _ => None,
        });
        let sheets = self.sheets.iter().map(|s| s.zone.clone());
        let mut names: Vec<String> = regions.chain(sheets).filter(|n| !n.is_empty()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Whether a symbol found at `at` is counted: not in a "don't count here" region and, if
    /// the sheet has "count only here" regions, inside one of them.
    pub fn in_scope(&self, sheet: u64, at: Point) -> bool {
        let mut only = false;
        let mut inside = false;
        for r in self.regions.iter().filter(|r| r.sheet == sheet) {
            let hit = crate::in_rect(at, r.rect, 0.0);
            match r.kind {
                RegionKind::Exclude if hit => return false,
                RegionKind::Only => {
                    only = true;
                    inside |= hit;
                }
                _ => {}
            }
        }
        !only || inside
    }

    /// How many found symbols and tags, of every count item, are counted inside a box on a
    /// sheet: what a "don't count here" region drawn there would take out.
    pub fn counted_inside(&self, sheet: u64, rect: Rect) -> usize {
        self.items
            .iter()
            .filter_map(Item::count)
            .flat_map(|c| &c.marks)
            .filter(|m| m.sheet == sheet && m.auto && crate::in_rect(m.at, rect, 0.0))
            .filter(|m| self.counts(m))
            .count()
    }

    /// Whether a mark is in the count: not removed by hand, and for a found hit, in a place
    /// that is counted. A mark added by hand always counts.
    pub fn counts(&self, mark: &Mark) -> bool {
        !mark.excluded && (!mark.auto || self.in_scope(mark.sheet, mark.at))
    }

    // ---- scale ----

    fn put_scale(&mut self, sheets: &[u64], scale: SheetScale) -> Result<()> {
        if !(scale.meters_per_point.is_finite() && scale.meters_per_point > 0.0) {
            return Err(TakeoffError::Invalid("the scale is not usable".into()));
        }
        let mut any = false;
        for s in self.sheets.iter_mut().filter(|s| sheets.contains(&s.id)) {
            s.scale = Some(scale.clone());
            any = true;
        }
        if any {
            Ok(())
        } else {
            Err(TakeoffError::Invalid("no such sheet".into()))
        }
    }

    /// Set the scale of `sheets` from text such as `1/8in=1ft` or `1:100`.
    pub fn set_scale(&mut self, sheets: &[u64], text: &str) -> Result<()> {
        let scale = Scale::parse(text.trim(), self.unit)?;
        self.put_scale(
            sheets,
            SheetScale {
                meters_per_point: scale.meters_per_point,
                source: ScaleSource::Typed {
                    text: text.trim().to_string(),
                },
            },
        )
    }

    /// Set the scale of `sheets` from two points clicked on a sheet and the real distance
    /// between them (`10ft`, `25'-6"`, `3m`; a bare number is in the job's unit).
    pub fn calibrate(&mut self, sheets: &[u64], a: Point, b: Point, length: &str) -> Result<()> {
        let on_sheet = dist(a, b);
        if !(valid_point(a) && valid_point(b)) || on_sheet < 1.0 {
            return Err(TakeoffError::Invalid(
                "the two calibration points are too close together".into(),
            ));
        }
        let (meters, _) = parse_length(length.trim(), self.unit).ok_or_else(|| {
            TakeoffError::Invalid(format!(
                "can't read the length '{}' (examples: 10ft, 25'-6\", 3m)",
                length.trim()
            ))
        })?;
        self.put_scale(
            sheets,
            SheetScale {
                meters_per_point: meters / on_sheet,
                source: ScaleSource::Calibrated {
                    a,
                    b,
                    length: length.trim().to_string(),
                },
            },
        )
    }

    pub fn clear_scale(&mut self, sheet: u64) {
        if let Some(s) = self.sheets.iter_mut().find(|s| s.id == sheet) {
            s.scale = None;
        }
    }

    /// A sheet length in points as a real length in the job's unit.
    pub fn real(&self, sheet: u64, points: f64) -> Option<f64> {
        let scale = self.sheet(sheet)?.scale.as_ref()?;
        Some(points * scale.meters_per_point / self.unit.meters())
    }

    // ---- items ----

    pub fn add_item(&mut self, name: &str, kind: ItemKind) -> u64 {
        let id = self.id();
        let color = PALETTE[self.items.len() % PALETTE.len()];
        self.items.push(Item {
            id,
            name: name.to_string(),
            color,
            hidden: false,
            group: String::new(),
            code: String::new(),
            kind,
        });
        id
    }

    pub fn add_count(&mut self, name: &str) -> u64 {
        self.add_item(name, ItemKind::Count(CountItem::default()))
    }

    pub fn add_length(&mut self, name: &str) -> u64 {
        self.add_item(name, ItemKind::Length(LengthItem::default()))
    }

    pub fn add_area(&mut self, name: &str) -> u64 {
        self.add_item(name, ItemKind::Area(AreaItem::default()))
    }

    pub fn add_volume(&mut self, name: &str) -> u64 {
        self.add_item(name, ItemKind::Volume(AreaItem::default()))
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Rename an item. A name can't be empty.
    /// Put an item in a group, or in none with an empty name.
    pub fn set_item_group(&mut self, id: u64, group: &str) -> Result<()> {
        self.item_mut(id)
            .ok_or_else(|| TakeoffError::Invalid("no such item".into()))?
            .group = group.trim().to_string();
        Ok(())
    }

    /// Set an item's code in an estimating program's database, or clear it with an empty one.
    pub fn set_item_code(&mut self, id: u64, code: &str) -> Result<()> {
        self.item_mut(id)
            .ok_or_else(|| TakeoffError::Invalid("no such item".into()))?
            .code = code.trim().to_string();
        Ok(())
    }

    /// The groups items are in, in the order they first appear in the list.
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for item in &self.items {
            let group = item.group.trim();
            if !group.is_empty() && !names.iter().any(|n| n == group) {
                names.push(group.to_string());
            }
        }
        names
    }

    pub fn rename_item(&mut self, id: u64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TakeoffError::Invalid("a name can't be empty".into()));
        }
        self.item_mut(id)
            .ok_or_else(|| TakeoffError::Invalid("no such item".into()))?
            .name = name.to_string();
        Ok(())
    }

    pub fn remove_item(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    fn count_mut(&mut self, item: u64) -> Result<&mut CountItem> {
        match self.item_mut(item).map(|i| &mut i.kind) {
            Some(ItemKind::Count(c)) => Ok(c),
            _ => Err(TakeoffError::Invalid("not a count item".into())),
        }
    }

    fn length_mut(&mut self, item: u64) -> Result<&mut LengthItem> {
        match self.item_mut(item).map(|i| &mut i.kind) {
            Some(ItemKind::Length(l)) => Ok(l),
            _ => Err(TakeoffError::Invalid("not a length item".into())),
        }
    }

    // ---- counts ----

    /// Set the symbol a count item looks for. Its found hits are dropped (they belonged to the
    /// old symbol); manual marks stay.
    pub fn set_symbol(&mut self, item: u64, symbol: Symbol) -> Result<()> {
        let c = self.count_mut(item)?;
        c.marks.retain(|m| !m.auto);
        c.symbol = Some(symbol);
        c.text = None;
        Ok(())
    }

    /// Set the text a count item looks for. Like a new symbol, it drops the found hits.
    pub fn set_text(&mut self, item: u64, query: TextQuery) -> Result<()> {
        if query.text.trim().is_empty() {
            return Err(TakeoffError::Invalid("type the text to count".into()));
        }
        let c = self.count_mut(item)?;
        c.marks.retain(|m| !m.auto);
        c.symbol = None;
        c.text = Some(TextQuery {
            text: query.text.trim().to_string(),
            whole_word: query.whole_word,
        });
        Ok(())
    }

    /// How close a click or a new hit must be to a mark to mean that mark.
    pub fn mark_radius(&self, item: u64) -> f64 {
        let size = self
            .item(item)
            .and_then(Item::count)
            .and_then(|c| c.symbol.as_ref())
            .map(|s| s.template.width.min(s.template.height) / 2.0);
        size.unwrap_or(6.0).clamp(3.0, 40.0)
    }

    /// Replace a sheet's found hits with a new matcher result. A new hit where the user had
    /// excluded one stays excluded, and a hit under a manual mark is not counted twice.
    pub fn merge_hits(&mut self, item: u64, sheet: u64, hits: &[Hit]) -> Result<()> {
        if self.sheet(sheet).is_none() {
            return Err(TakeoffError::Invalid("no such sheet".into()));
        }
        let radius = self.mark_radius(item);
        let mut next = self.next_id.max(1);
        let c = self.count_mut(item)?;
        let was_excluded: Vec<Point> = c
            .marks
            .iter()
            .filter(|m| m.sheet == sheet && m.auto && m.excluded)
            .map(|m| m.at)
            .collect();
        c.marks.retain(|m| !(m.sheet == sheet && m.auto));
        let manual: Vec<Point> = c
            .marks
            .iter()
            .filter(|m| m.sheet == sheet)
            .map(|m| m.at)
            .collect();
        // Each correction applies to the one hit nearest to it, not to every hit within reach:
        // two symbols drawn close together stay two.
        let nearest = |points: &[Point]| {
            let mut claimed = vec![false; hits.len()];
            for p in points {
                let best = hits
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| valid_point(h.center) && dist(*p, h.center) <= radius)
                    .min_by(|a, b| dist(*p, a.1.center).total_cmp(&dist(*p, b.1.center)));
                if let Some((i, _)) = best {
                    claimed[i] = true;
                }
            }
            claimed
        };
        let (under_manual, excluded) = (nearest(&manual), nearest(&was_excluded));
        for (i, hit) in hits.iter().enumerate() {
            if !valid_point(hit.center) || under_manual[i] {
                continue;
            }
            c.marks.push(Mark {
                id: next,
                sheet,
                at: hit.center,
                rect: Some(hit.rect),
                auto: true,
                excluded: excluded[i],
            });
            next += 1;
        }
        self.next_id = next;
        Ok(())
    }

    /// Take a found hit out of the count, as a click on it would. `at` is the hit's centre.
    /// Returns whether there was such a hit.
    pub fn exclude_found(&mut self, item: u64, sheet: u64, at: Point) -> bool {
        let Ok(c) = self.count_mut(item) else {
            return false;
        };
        let mark = c
            .marks
            .iter_mut()
            .filter(|m| m.sheet == sheet && m.auto && dist(m.at, at) < 0.05)
            .min_by(|a, b| dist(a.at, at).total_cmp(&dist(b.at, at)));
        match mark {
            Some(m) => {
                m.excluded = true;
                true
            }
            None => false,
        }
    }

    /// Add a copy of the symbol the matcher would not find for itself, as a mark added by hand
    /// with its own box: it stays through a re-count.
    pub fn add_found_mark(&mut self, item: u64, sheet: u64, hit: &Hit) -> Result<u64> {
        if self.sheet(sheet).is_none() || !valid_point(hit.center) {
            return Err(TakeoffError::Invalid("not a place on a sheet".into()));
        }
        let id = self.id();
        self.count_mut(item)?.marks.push(Mark {
            id,
            sheet,
            at: hit.center,
            rect: Some(hit.rect),
            auto: false,
            excluded: false,
        });
        Ok(id)
    }

    /// The mark of `item` under `at` on `sheet`: inside its box, or within `radius` of it. A
    /// found hit that isn't counted where it is (see [`Job::in_scope`]) is not shown, so it
    /// can't be picked.
    pub fn mark_at(&self, item: u64, sheet: u64, at: Point, radius: f64) -> Option<&Mark> {
        let c = self.item(item)?.count()?;
        c.marks
            .iter()
            .filter(|m| m.sheet == sheet && (!m.auto || self.in_scope(m.sheet, m.at)))
            .filter(|m| {
                dist(m.at, at) <= radius
                    || m.rect
                        .is_some_and(|r| crate::in_rect(at, r, radius.min(2.0)))
            })
            // A mark that is shown wins over a removed one lying unseen beside it.
            .min_by(|a, b| {
                a.excluded
                    .cmp(&b.excluded)
                    .then(dist(a.at, at).total_cmp(&dist(b.at, at)))
            })
    }

    /// The size of an item's symbol as picked, if it has one.
    fn symbol_size(&self, item: u64) -> Option<(f64, f64)> {
        let s = self.item(item)?.count()?.symbol.as_ref()?;
        Some((s.template.width, s.template.height))
    }

    /// The box to highlight for a mark: its own, or one of the symbol's size around it.
    pub fn mark_box(&self, item: u64, mark: &Mark) -> Rect {
        if let Some(r) = mark.rect {
            return r;
        }
        let r = self.mark_radius(item);
        let (w, h) = self.symbol_size(item).unwrap_or((r * 2.0, r * 2.0));
        let [x, y] = mark.at;
        [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
    }

    /// Move a counted mark to `to`. A found hit stays where the matcher saw it, no longer
    /// counted, and a hand mark takes its place at `to`: counting again then neither brings the
    /// old one back nor loses the moved one. Returns the id of the mark now at `to`.
    pub fn move_mark(&mut self, item: u64, mark: u64, to: Point) -> Result<u64> {
        if !valid_point(to) {
            return Err(TakeoffError::Invalid("not a point on the sheet".into()));
        }
        let id = self.id();
        let c = self.count_mut(item)?;
        let m = c
            .marks
            .iter_mut()
            .find(|m| m.id == mark && !m.excluded)
            .ok_or_else(|| TakeoffError::Invalid("no such mark".into()))?;
        let (dx, dy) = (to[0] - m.at[0], to[1] - m.at[1]);
        let rect = m.rect.map(|r| [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy]);
        if !m.auto {
            m.at = to;
            m.rect = rect;
            return Ok(mark);
        }
        m.excluded = true;
        let sheet = m.sheet;
        c.marks.push(Mark {
            id,
            sheet,
            at: to,
            rect,
            auto: false,
            excluded: false,
        });
        Ok(id)
    }

    /// A click with the count tool: on a found hit it toggles whether the hit is counted, on a
    /// manual mark it removes the mark, and anywhere else it adds a manual mark.
    pub fn toggle_mark(&mut self, item: u64, sheet: u64, at: Point) -> Result<MarkEdit> {
        if !valid_point(at) {
            return Err(TakeoffError::Invalid("not a point on the sheet".into()));
        }
        if self.sheet(sheet).is_none() {
            return Err(TakeoffError::Invalid("no such sheet".into()));
        }
        let radius = self.mark_radius(item);
        let under = self.mark_at(item, sheet, at, radius).map(|m| m.id);
        let id = self.id();
        let rect = self.symbol_size(item).map(|(w, h)| {
            [
                at[0] - w / 2.0,
                at[1] - h / 2.0,
                at[0] + w / 2.0,
                at[1] + h / 2.0,
            ]
        });
        let c = self.count_mut(item)?;
        match under.and_then(|id| c.marks.iter().position(|m| m.id == id)) {
            Some(i) if c.marks[i].auto => {
                c.marks[i].excluded = !c.marks[i].excluded;
                Ok(if c.marks[i].excluded {
                    MarkEdit::Excluded
                } else {
                    MarkEdit::Restored
                })
            }
            Some(i) => {
                c.marks.remove(i);
                Ok(MarkEdit::Removed)
            }
            None => {
                c.marks.push(Mark {
                    id,
                    sheet,
                    at,
                    rect,
                    auto: false,
                    excluded: false,
                });
                Ok(MarkEdit::Added)
            }
        }
    }

    // ---- lengths ----

    /// Add a measured run to a length item. Paths with fewer than two points are dropped.
    pub fn add_run(
        &mut self,
        item: u64,
        sheet: u64,
        paths: Vec<Vec<Point>>,
        traced: bool,
    ) -> Result<u64> {
        if self.sheet(sheet).is_none() {
            return Err(TakeoffError::Invalid("no such sheet".into()));
        }
        let paths: Vec<Vec<Point>> = paths
            .into_iter()
            .map(|p| {
                p.into_iter()
                    .filter(|q| valid_point(*q))
                    .collect::<Vec<_>>()
            })
            .filter(|p| p.len() >= 2)
            .collect();
        if path_length(&paths) <= 0.0 {
            return Err(TakeoffError::Invalid(
                "the measurement has no length".into(),
            ));
        }
        let id = self.id();
        self.length_mut(item)?.runs.push(Run {
            id,
            sheet,
            name: String::new(),
            paths,
            traced,
        });
        Ok(id)
    }

    /// Name one measurement, or clear its name with an empty string.
    pub fn name_run(&mut self, item: u64, run: u64, name: &str) -> Result<()> {
        let l = self.length_mut(item)?;
        let run = l
            .runs
            .iter_mut()
            .find(|r| r.id == run)
            .ok_or_else(|| TakeoffError::Invalid("no such measurement".into()))?;
        run.name = name.trim().to_string();
        Ok(())
    }

    pub fn remove_run(&mut self, item: u64, run: u64) -> bool {
        let Ok(l) = self.length_mut(item) else {
            return false;
        };
        let before = l.runs.len();
        l.runs.retain(|r| r.id != run);
        l.runs.len() != before
    }

    /// The run nearest to `at` on `sheet`, within `radius`: `(item, run)`. Hidden items are
    /// passed over.
    pub fn run_at(&self, sheet: u64, at: Point, radius: f64) -> Option<(u64, u64)> {
        let mut best: Option<(f64, u64, u64)> = None;
        for item in self.items.iter().filter(|i| !i.hidden) {
            let Some(l) = item.length() else { continue };
            for run in l.runs.iter().filter(|r| r.sheet == sheet) {
                let d = run.distance(at);
                if d <= radius && best.is_none_or(|(b, _, _)| d < b) {
                    best = Some((d, item.id, run.id));
                }
            }
        }
        best.map(|(_, item, run)| (item, run))
    }

    // ---- areas and volumes ----

    fn shapes_mut(&mut self, item: u64) -> Result<&mut AreaItem> {
        match self.item_mut(item).map(|i| &mut i.kind) {
            Some(ItemKind::Area(a) | ItemKind::Volume(a)) => Ok(a),
            _ => Err(TakeoffError::Invalid("not an area or volume item".into())),
        }
    }

    /// A height or depth such as `8ft`, `6in` or `2.5` (a bare number is in the job's unit).
    pub fn parse_depth(&self, text: &str) -> Result<Depth> {
        match parse_length(text, self.unit) {
            Some((meters, _)) if meters > 0.0 && meters.is_finite() => Ok(Depth {
                text: text.trim().to_string(),
                meters,
            }),
            _ => Err(TakeoffError::Invalid(format!(
                "can't read \"{}\" as a height or depth; try 8ft, 6in or 2.5m",
                text.trim()
            ))),
        }
    }

    /// Add a shape to an area item, or with a height or depth to a volume item.
    pub fn add_shape(
        &mut self,
        item: u64,
        sheet: u64,
        outline: Outline,
        depth: Option<&str>,
    ) -> Result<u64> {
        if self.sheet(sheet).is_none() {
            return Err(TakeoffError::Invalid("no such sheet".into()));
        }
        if !outline.valid() {
            return Err(TakeoffError::Invalid("the shape has no area".into()));
        }
        let volume = self.item(item).map(Item::what) == Some(Kind::Volume);
        let depth = match (volume, depth) {
            (true, Some(text)) => Some(self.parse_depth(text)?),
            (true, None) => {
                return Err(TakeoffError::Invalid(
                    "a volume needs a height or depth".into(),
                ));
            }
            (false, _) => None,
        };
        let id = self.id();
        self.shapes_mut(item)?.shapes.push(Shape {
            id,
            sheet,
            name: String::new(),
            outline,
            holes: Vec::new(),
            depth,
        });
        Ok(id)
    }

    /// Cut an opening out of a shape. Its middle must be inside the shape.
    pub fn add_hole(&mut self, item: u64, shape: u64, hole: Outline) -> Result<()> {
        if !hole.valid() {
            return Err(TakeoffError::Invalid("the cut-out has no area".into()));
        }
        let a = self.shapes_mut(item)?;
        let s = a
            .shapes
            .iter_mut()
            .find(|s| s.id == shape)
            .ok_or_else(|| TakeoffError::Invalid("no such shape".into()))?;
        // The whole cut-out must be inside the outline and clear of the other cut-outs:
        // otherwise more would be taken off than is there.
        let rim = hole.rim();
        if !rim.iter().all(|p| s.outline.contains(*p, 0.05)) {
            return Err(TakeoffError::Invalid(
                "the cut-out must be wholly inside the area it is taken out of".into(),
            ));
        }
        let overlaps = s.holes.iter().any(|h| {
            rim.iter().any(|p| h.contains(*p, -0.05))
                || h.rim().iter().any(|p| hole.contains(*p, -0.05))
        });
        if overlaps {
            return Err(TakeoffError::Invalid(
                "the cut-out overlaps another one".into(),
            ));
        }
        if hole.area() >= s.area() {
            return Err(TakeoffError::Invalid(
                "the cut-out is as large as what is left of the area".into(),
            ));
        }
        s.holes.push(hole);
        Ok(())
    }

    /// Put back everything cut out of a shape.
    pub fn clear_holes(&mut self, item: u64, shape: u64) -> Result<()> {
        let a = self.shapes_mut(item)?;
        let s = a
            .shapes
            .iter_mut()
            .find(|s| s.id == shape)
            .ok_or_else(|| TakeoffError::Invalid("no such shape".into()))?;
        s.holes.clear();
        Ok(())
    }

    pub fn remove_shape(&mut self, item: u64, shape: u64) -> bool {
        let Ok(a) = self.shapes_mut(item) else {
            return false;
        };
        let before = a.shapes.len();
        a.shapes.retain(|s| s.id != shape);
        a.shapes.len() != before
    }

    /// The smallest shape on `sheet` that `at` is inside: `(item, shape)`.
    pub fn shape_at(&self, sheet: u64, at: Point, eps: f64) -> Option<(u64, u64)> {
        let mut best: Option<(f64, u64, u64)> = None;
        for item in self.items.iter().filter(|i| !i.hidden) {
            for s in item.shapes().unwrap_or_default() {
                let area = s.outline.area();
                if s.sheet == sheet && s.contains(at, eps) && best.is_none_or(|(b, _, _)| area < b)
                {
                    best = Some((area, item.id, s.id));
                }
            }
        }
        best.map(|(_, item, shape)| (item, shape))
    }

    /// A shape's real area in the job's unit squared, or its volume in that unit cubed if it
    /// has a depth. `None` while its sheet has no scale.
    pub fn quantity(&self, shape: &Shape) -> Option<f64> {
        let k = self.real(shape.sheet, 1.0)?;
        let area = shape.area() * k * k;
        Some(match &shape.depth {
            Some(d) => area * d.meters / self.unit.meters(),
            None => area,
        })
    }

    /// The name of a run or a shape, to read or change.
    pub fn measurement_name_mut(&mut self, item: u64, id: u64) -> Option<&mut String> {
        match &mut self.item_mut(item)?.kind {
            ItemKind::Length(l) => l.runs.iter_mut().find(|r| r.id == id).map(|r| &mut r.name),
            ItemKind::Area(a) | ItemKind::Volume(a) => a
                .shapes
                .iter_mut()
                .find(|s| s.id == id)
                .map(|s| &mut s.name),
            ItemKind::Count(_) => None,
        }
    }

    /// Name one run or shape, or clear its name with an empty string.
    pub fn name_measurement(&mut self, item: u64, id: u64, name: &str) -> Result<()> {
        let slot = self
            .measurement_name_mut(item, id)
            .ok_or_else(|| TakeoffError::Invalid("no such measurement".into()))?;
        *slot = name.trim().to_string();
        Ok(())
    }

    // ---- results ----

    /// A length item's length to order from what was measured (in the job's unit): drops for
    /// its runs and for `marks` counted symbols, the multiplier, then waste.
    pub fn order(&self, l: &LengthItem, measured: f64, runs: usize, marks: usize) -> f64 {
        let drop = l
            .drop
            .as_ref()
            .map_or(0.0, |d| d.meters / self.unit.meters());
        let drops = runs as f64 * f64::from(l.drops_per_run) + marks as f64;
        let multiplier = if l.multiplier.is_finite() && l.multiplier > 0.0 {
            l.multiplier
        } else {
            1.0
        };
        let waste = if l.waste.is_finite() {
            l.waste.max(0.0)
        } else {
            0.0
        };
        (measured + drop * drops) * multiplier * (1.0 + waste / 100.0)
    }

    /// The counted marks of the count item whose symbols add drops to a length item.
    fn drop_marks(&self, l: &LengthItem) -> Vec<&Mark> {
        let marks = l
            .drop_for
            .and_then(|id| self.item(id))
            .and_then(Item::count)
            .map(|c| c.marks.as_slice())
            .unwrap_or_default();
        marks.iter().filter(|m| self.counts(m)).collect()
    }

    /// Where a run is, for putting it in a zone: halfway along its first path.
    fn run_anchor(run: &Run) -> Point {
        let path = run.paths.first().map(Vec::as_slice).unwrap_or_default();
        let mut left = path_length(std::slice::from_ref(&path.to_vec())) / 2.0;
        for w in path.windows(2) {
            let d = dist(w[0], w[1]);
            if d >= left && d > 0.0 {
                let t = left / d;
                return [
                    w[0][0] + (w[1][0] - w[0][0]) * t,
                    w[0][1] + (w[1][1] - w[0][1]) * t,
                ];
            }
            left -= d;
        }
        path.first().copied().unwrap_or([0.0, 0.0])
    }

    /// The quantities by zone: see [`Summary::zones`].
    fn zone_rows(&self) -> Vec<ZoneRow> {
        let names = self.zone_names();
        if names.is_empty() {
            return Vec::new();
        }
        // Named zones in order, then what is in none.
        let zones: Vec<&str> = names.iter().map(String::as_str).chain([""]).collect();
        let index: std::collections::HashMap<&str, usize> =
            zones.iter().enumerate().map(|(i, z)| (*z, i)).collect();
        let slot = |sheet: u64, at: Point| {
            index
                .get(self.zone_at(sheet, at))
                .copied()
                .unwrap_or(zones.len() - 1)
        };
        #[derive(Clone, Default)]
        struct Acc {
            quantity: f64,
            unscaled: usize,
            any: bool,
            runs: usize,
            marks: usize,
        }
        let mut out = Vec::new();
        for item in &self.items {
            let mut acc = vec![Acc::default(); zones.len()];
            match &item.kind {
                ItemKind::Count(c) => {
                    for m in c.marks.iter().filter(|m| self.counts(m)) {
                        let a = &mut acc[slot(m.sheet, m.at)];
                        a.quantity += 1.0;
                        a.any = true;
                    }
                }
                ItemKind::Length(l) => {
                    for run in &l.runs {
                        let a = &mut acc[slot(run.sheet, Self::run_anchor(run))];
                        a.any = true;
                        match self.real(run.sheet, run.length()) {
                            Some(v) => {
                                a.quantity += v;
                                a.runs += 1;
                            }
                            None => a.unscaled += 1,
                        }
                    }
                    if l.drop.as_ref().is_some_and(|d| d.meters > 0.0) {
                        for m in self.drop_marks(l) {
                            let a = &mut acc[slot(m.sheet, m.at)];
                            a.marks += 1;
                            a.any = true;
                        }
                    }
                    for a in &mut acc {
                        a.quantity = self.order(l, a.quantity, a.runs, a.marks);
                    }
                }
                ItemKind::Area(area) | ItemKind::Volume(area) => {
                    for s in &area.shapes {
                        let a = &mut acc[slot(s.sheet, s.outline.center())];
                        a.any = true;
                        match self.quantity(s) {
                            Some(v) => a.quantity += v,
                            None => a.unscaled += 1,
                        }
                    }
                }
            }
            for (zone, a) in zones.iter().zip(acc) {
                if a.any {
                    out.push(ZoneRow {
                        item: item.id,
                        zone: zone.to_string(),
                        kind: item.what(),
                        quantity: a.quantity,
                        unscaled: a.unscaled,
                    });
                }
            }
        }
        out
    }

    /// Counts and lengths by item and sheet, in item then sheet order. Sheets with nothing on
    /// them for an item are left out.
    ///
    /// Each item's marks, runs and shapes are sorted by sheet once, in the order they are kept,
    /// so a big takeoff on many sheets is not gone through once per sheet; sums are taken in
    /// the same order as before, so the totals are the same to the last digit.
    pub fn summary(&self) -> Summary {
        use std::collections::HashMap;
        /// What an item has on each sheet, by sheet id, in the item's own order.
        fn by_sheet<'a, T>(all: impl IntoIterator<Item = (u64, &'a T)>) -> HashMap<u64, Vec<&'a T>>
        where
            T: 'a,
        {
            let mut out: HashMap<u64, Vec<&T>> = HashMap::new();
            for (sheet, t) in all {
                out.entry(sheet).or_default().push(t);
            }
            out
        }
        let mut out = Summary {
            unit: Some(self.unit),
            zones: self.zone_rows(),
            ..Summary::default()
        };
        for item in &self.items {
            match &item.kind {
                ItemKind::Count(c) => {
                    let marks = by_sheet(c.marks.iter().map(|m| (m.sheet, m)));
                    for sheet in &self.sheets {
                        let Some(marks) = marks.get(&sheet.id) else {
                            continue;
                        };
                        let (mut found, mut added, mut excluded, mut outside) = (0, 0, 0, 0);
                        for m in marks {
                            match (m.auto, m.excluded) {
                                (_, true) => excluded += 1,
                                (true, false) if !self.in_scope(m.sheet, m.at) => outside += 1,
                                (true, false) => found += 1,
                                (false, false) => added += 1,
                            }
                        }
                        if found + added + excluded + outside > 0 {
                            out.counts.push(CountRow {
                                item: item.id,
                                sheet: sheet.id,
                                found,
                                added,
                                excluded,
                                outside,
                                total: found + added,
                            });
                        }
                    }
                }
                ItemKind::Area(a) | ItemKind::Volume(a) => {
                    let shapes = by_sheet(a.shapes.iter().map(|s| (s.sheet, s)));
                    for sheet in &self.sheets {
                        let Some(shapes) = shapes.get(&sheet.id) else {
                            continue;
                        };
                        out.areas.push(AreaRow {
                            item: item.id,
                            sheet: sheet.id,
                            shapes: shapes.len(),
                            points2: shapes.iter().map(|s| s.area()).sum(),
                            around: shapes.iter().map(|s| s.outline.perimeter()).sum(),
                            perimeter: self
                                .real(sheet.id, shapes.iter().map(|s| s.outline.perimeter()).sum()),
                            volume: item.what() == Kind::Volume,
                            quantity: shapes.iter().map(|s| self.quantity(s)).sum(),
                        });
                    }
                }
                ItemKind::Length(l) => {
                    let runs = by_sheet(l.runs.iter().map(|r| (r.sheet, r)));
                    // The counted symbols that add a drop to this item, by sheet.
                    let mut drops: HashMap<u64, usize> = HashMap::new();
                    if l.drop.as_ref().is_some_and(|d| d.meters > 0.0) {
                        for m in self.drop_marks(l) {
                            *drops.entry(m.sheet).or_default() += 1;
                        }
                    }
                    for sheet in &self.sheets {
                        let runs = runs.get(&sheet.id).map(Vec::as_slice).unwrap_or_default();
                        let marks = drops.get(&sheet.id).copied().unwrap_or(0);
                        // A sheet with none of the item's runs still adds to what is ordered
                        // if symbols counted on it each add a drop.
                        if runs.is_empty() && marks == 0 {
                            continue;
                        }
                        let points: f64 = runs.iter().map(|r| r.length()).sum();
                        let length = if runs.is_empty() {
                            Some(0.0)
                        } else {
                            self.real(sheet.id, points)
                        };
                        out.lengths.push(LengthRow {
                            item: item.id,
                            sheet: sheet.id,
                            runs: runs.len(),
                            points,
                            length,
                            order: length.map(|v| self.order(l, v, runs.len(), marks)),
                        });
                    }
                }
            }
        }
        out
    }

    /// The summary as CSV: one row per item and sheet, then one total row per item. Measurements
    /// that were given a name of their own follow in a second table; they are already part of
    /// the totals above.
    pub fn csv(&self) -> String {
        let s = self.summary();
        let unit = self.unit.name();
        // Where items are in groups, every table has the group as its first column; where
        // none is, the tables are as they always were.
        let grouped = self.items.iter().any(|i| !i.group.trim().is_empty());
        let lead = |item: Option<&Item>| match (grouped, item) {
            (true, Some(i)) => format!("{},", csv_field(i.group.trim())),
            (true, None) => ",".to_string(),
            (false, _) => String::new(),
        };
        let heading = if grouped { "group," } else { "" };
        let mut out =
            format!("{heading}item,type,drawing,quantity,unit,found,added,excluded,note\n");
        let sheet_name = |id: u64| self.sheet(id).map_or(String::new(), |s| s.name.clone());
        for item in &self.items {
            let name = format!("{}{}", lead(Some(item)), csv_field(&item.name));
            if item.is_count() {
                for r in s.counts.iter().filter(|r| r.item == item.id) {
                    out.push_str(&format!(
                        "{name},count,{},{},ea,{},{},{},\n",
                        csv_field(&sheet_name(r.sheet)),
                        r.total,
                        r.found,
                        r.added,
                        r.excluded
                    ));
                }
                out.push_str(&format!(
                    "{name},count,TOTAL,{},ea,,,,\n",
                    s.count_total(item.id)
                ));
            } else if item.shapes().is_some() {
                let volume = item.what() == Kind::Volume;
                let (kind, power) = if volume {
                    ("volume", "cu")
                } else {
                    ("area", "sq")
                };
                for r in s.areas.iter().filter(|r| r.item == item.id) {
                    let sheet = csv_field(&sheet_name(r.sheet));
                    match r.quantity {
                        Some(v) => out.push_str(&format!(
                            "{name},{kind},{sheet},{v:.2},{power} {unit},,,,\n"
                        )),
                        None if volume => out
                            .push_str(&format!("{name},{kind},{sheet},,,,,,sheet has no scale\n")),
                        None => out.push_str(&format!(
                            "{name},{kind},{sheet},{:.2},sq in on sheet,,,,sheet has no scale\n",
                            r.points2 / 5184.0
                        )),
                    }
                }
                let (total, missing) = s.area_total(item.id);
                let note = if missing > 0 {
                    format!("{missing} sheet(s) without a scale are not included")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{name},{kind},TOTAL,{total:.2},{power} {unit},,,,{}\n",
                    csv_field(&note)
                ));
                if !volume {
                    out.push_str(&format!(
                        "{name},perimeter,TOTAL,{:.2},{unit},,,,{}\n",
                        s.perimeter_total(item.id),
                        csv_field(&note)
                    ));
                }
            } else {
                for r in s.lengths.iter().filter(|r| r.item == item.id) {
                    let sheet = csv_field(&sheet_name(r.sheet));
                    match r.length {
                        Some(v) => {
                            out.push_str(&format!("{name},length,{sheet},{v:.2},{unit},,,,\n"))
                        }
                        None => out.push_str(&format!(
                            "{name},length,{sheet},{:.2},in on sheet,,,,sheet has no scale\n",
                            r.points / 72.0
                        )),
                    }
                }
                let (total, missing) = s.length_total(item.id);
                let note = if missing > 0 {
                    format!("{missing} sheet(s) without a scale are not included")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{name},length,TOTAL,{total:.2},{unit},,,,{}\n",
                    csv_field(&note)
                ));
                if let Some(l) = item.length().filter(|l| l.has_extras()) {
                    let mut how = vec![format!("measured {total:.2} {unit}")];
                    if let Some(d) = l.drop.as_ref().filter(|_| l.drops_per_run > 0) {
                        how.push(format!("{} x {} per run", l.drops_per_run, d.text));
                    }
                    if let (Some(d), Some(other)) = (&l.drop, l.drop_for.and_then(|i| self.item(i)))
                    {
                        how.push(format!("{} per {}", d.text, other.name));
                    }
                    if l.multiplier != 1.0 {
                        how.push(format!("x {}", l.multiplier));
                    }
                    if l.waste != 0.0 {
                        how.push(format!("+ {}% waste", l.waste));
                    }
                    out.push_str(&format!(
                        "{name},length to order,TOTAL,{:.2},{unit},,,,{}\n",
                        s.order_total(item.id),
                        csv_field(&how.join(", "))
                    ));
                }
            }
        }
        let mut named = String::new();
        for item in &self.items {
            let power = if item.what() == Kind::Volume {
                "cu"
            } else {
                "sq"
            };
            for shape in item.shapes().unwrap_or_default() {
                if shape.name.is_empty() {
                    continue;
                }
                let depth = shape
                    .depth
                    .as_ref()
                    .map_or(String::new(), |d| format!("{} high or deep", d.text));
                let row = match self.quantity(shape) {
                    Some(v) => format!("{v:.2},{power} {unit},{}", csv_field(&depth)),
                    None => ",,sheet has no scale".to_string(),
                };
                named.push_str(&format!(
                    "{}{},{},{},{row}\n",
                    lead(Some(item)),
                    csv_field(&shape.name),
                    csv_field(&item.name),
                    csv_field(&sheet_name(shape.sheet)),
                ));
            }
            let Some(l) = item.length() else { continue };
            for run in l.runs.iter().filter(|r| !r.name.is_empty()) {
                let (quantity, unit, note) = match self.real(run.sheet, run.length()) {
                    Some(v) => (v, unit, ""),
                    None => (run.length() / 72.0, "in on sheet", "sheet has no scale"),
                };
                named.push_str(&format!(
                    "{}{},{},{},{quantity:.2},{unit},{note}\n",
                    lead(Some(item)),
                    csv_field(&run.name),
                    csv_field(&item.name),
                    csv_field(&sheet_name(run.sheet)),
                ));
            }
        }
        if !named.is_empty() {
            out.push_str(&format!(
                "\n{heading}measurement,item,drawing,quantity,unit,note\n"
            ));
            out.push_str(&named);
        }
        if !s.zones.is_empty() {
            out.push_str(&format!("\n{heading}zone,item,type,quantity,unit,note\n"));
            for z in &s.zones {
                let name = self.item(z.item).map_or("", |i| i.name.as_str());
                let zone = if z.zone.is_empty() {
                    "(no zone)"
                } else {
                    &z.zone
                };
                let extras = self
                    .item(z.item)
                    .and_then(Item::length)
                    .is_some_and(LengthItem::has_extras);
                let (kind, quantity, unit) = match z.kind {
                    Kind::Count => ("count", format!("{:.0}", z.quantity), "ea".to_string()),
                    Kind::Length if extras => (
                        "length to order",
                        format!("{:.2}", z.quantity),
                        unit.to_string(),
                    ),
                    Kind::Length => ("length", format!("{:.2}", z.quantity), unit.to_string()),
                    Kind::Area => ("area", format!("{:.2}", z.quantity), format!("sq {unit}")),
                    Kind::Volume => ("volume", format!("{:.2}", z.quantity), format!("cu {unit}")),
                };
                let note = if z.unscaled > 0 {
                    format!("{} on sheets without a scale are not included", z.unscaled)
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{}{},{},{kind},{quantity},{unit},{}\n",
                    lead(self.item(z.item)),
                    csv_field(zone),
                    csv_field(name),
                    csv_field(&note)
                ));
            }
        }
        out
    }

    /// The quantities as a flat list for an estimating program to import, in the layout
    /// commonly used for Accubid: `Item,Qty,Unit,Part,Location`, then `Group` and `Note`.
    ///
    /// One row per item, or per item and zone where the takeoff has zones (`Location` is the
    /// zone). `Qty` is what is bought: a count, a length to order where the item has
    /// conductors, drops or waste and the measured length otherwise, an area or a volume.
    /// `Part` is the item's code. What is on sheets without a scale has no real quantity:
    /// it is not in `Qty`, and `Note` says so.
    ///
    /// Accubid publishes no fixed layout: its import asks which column is which. The first
    /// five columns follow the open-source Trade BOM Normalizer's Accubid template.
    pub fn accubid_csv(&self) -> String {
        let s = self.summary();
        let unit = self.unit.name();
        let mut out = String::from("Item,Qty,Unit,Part,Location,Group,Note\n");
        let unit_of = |kind: Kind| match kind {
            Kind::Count => "ea".to_string(),
            Kind::Length => unit.to_string(),
            Kind::Area => format!("sq {unit}"),
            Kind::Volume => format!("cu {unit}"),
        };
        let amount = |kind: Kind, v: f64| match kind {
            Kind::Count => format!("{v:.0}"),
            _ => format!("{v:.2}"),
        };
        let mut row = |item: &Item, quantity: f64, zone: &str, unscaled: usize| {
            if quantity <= 0.0 && unscaled == 0 {
                return;
            }
            let mut notes = Vec::new();
            if item.length().is_some_and(LengthItem::has_extras) {
                notes.push("length to order: with conductors, drops and waste".to_string());
            }
            if unscaled > 0 {
                notes.push(format!(
                    "{unscaled} on sheets without a scale are NOT included"
                ));
            }
            out.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                csv_field(&item.name),
                amount(item.what(), quantity),
                unit_of(item.what()),
                csv_field(item.code.trim()),
                csv_field(zone),
                csv_field(item.group.trim()),
                csv_field(&notes.join("; "))
            ));
        };
        for item in &self.items {
            if !s.zones.is_empty() {
                for z in s.zones.iter().filter(|z| z.item == item.id) {
                    row(item, z.quantity, &z.zone, z.unscaled);
                }
                continue;
            }
            let (quantity, unscaled) = match item.what() {
                Kind::Count => (s.count_total(item.id) as f64, 0),
                Kind::Length => {
                    let (measured, unscaled) = s.length_total(item.id);
                    let extras = item.length().is_some_and(LengthItem::has_extras);
                    let quantity = if extras {
                        s.order_total(item.id)
                    } else {
                        measured
                    };
                    (quantity, unscaled)
                }
                Kind::Area | Kind::Volume => s.area_total(item.id),
            };
            row(item, quantity, "", unscaled);
        }
        out
    }

    // ---- files ----

    /// Save as JSON. Drawings beside or below the job file are stored by relative path, so the
    /// job folder can be moved.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut copy = self.clone();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            for s in &mut copy.sheets {
                if let Ok(rel) = s.file.strip_prefix(dir) {
                    s.file = rel.to_path_buf();
                }
                if let Some(p) = &mut s.previous
                    && let Ok(rel) = p.file.strip_prefix(dir)
                {
                    p.file = rel.to_path_buf();
                }
            }
        }
        let text =
            serde_json::to_string_pretty(&copy).map_err(|e| TakeoffError::Job(e.to_string()))?;
        // Written beside the file and moved over it, so a crash or a full disk part-way
        // leaves the takeoff that was there.
        let io = |source| TakeoffError::Io {
            path: path.display().to_string(),
            source,
        };
        let mut temp = path.as_os_str().to_owned();
        temp.push(".saving");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, text).map_err(io)?;
        std::fs::rename(&temp, path).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            io(e)
        })
    }

    pub fn load(path: &Path) -> Result<Job> {
        let data = crate::read(path)?;
        let mut job: Job =
            serde_json::from_slice(&data).map_err(|e| TakeoffError::Job(e.to_string()))?;
        if job.version > VERSION {
            return Err(TakeoffError::Job(format!(
                "it was saved by a newer version (format {})",
                job.version
            )));
        }
        if let Some(dir) = path.parent() {
            for s in &mut job.sheets {
                if s.file.is_relative() {
                    s.file = dir.join(&s.file);
                }
                if let Some(p) = &mut s.previous
                    && p.file.is_relative()
                {
                    p.file = dir.join(&p.file);
                }
            }
        }
        // Earlier versions kept a traced run as a two-point path per line. Joined the way a
        // fresh trace is, so the same lines traced again are known to be measured already.
        for item in &mut job.items {
            if let ItemKind::Length(l) = &mut item.kind {
                for run in &mut l.runs {
                    if run.traced && run.paths.len() > 1 && run.paths.iter().all(|p| p.len() == 2) {
                        let lines: Vec<[Point; 2]> =
                            run.paths.iter().map(|p| [p[0], p[1]]).collect();
                        run.paths = crate::runs::polylines(&lines);
                    }
                }
            }
        }
        // Ids are trusted nowhere: make sure new ones can't collide with loaded ones.
        let used = job
            .sheets
            .iter()
            .map(|s| s.id)
            .chain(job.items.iter().map(|i| i.id))
            .chain(job.regions.iter().map(|r| r.id))
            .chain(job.items.iter().flat_map(|i| match &i.kind {
                ItemKind::Count(c) => c.marks.iter().map(|m| m.id).collect::<Vec<_>>(),
                ItemKind::Length(l) => l.runs.iter().map(|r| r.id).collect(),
                ItemKind::Area(a) | ItemKind::Volume(a) => a.shapes.iter().map(|s| s.id).collect(),
            }))
            .max()
            .unwrap_or(0);
        job.next_id = job.next_id.max(used.saturating_add(1));
        Ok(job)
    }
}
