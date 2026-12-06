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
}

impl Symbol {
    pub fn options(&self) -> MatchOptions {
        MatchOptions {
            tolerance: self.tolerance,
            min_score: self.min_score,
            rotation: self.rotation,
            mirror: self.mirror,
            max_clutter: None,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LengthItem {
    #[serde(default)]
    pub runs: Vec<Run>,
}

/// The outline of a measured area, in points on the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
}

impl Outline {
    /// Area in square points.
    pub fn area(&self) -> f64 {
        match self {
            Outline::Circle { radius, .. } => std::f64::consts::PI * radius * radius,
            Outline::Rect { rect } => (rect[2] - rect[0]) * (rect[3] - rect[1]),
        }
    }

    pub fn center(&self) -> Point {
        match self {
            Outline::Circle { center, .. } => *center,
            Outline::Rect { rect } => [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
        }
    }

    /// Whether `at` is inside the outline, or within `eps` of it.
    pub fn contains(&self, at: Point, eps: f64) -> bool {
        match self {
            Outline::Circle { center, radius } => dist(*center, at) <= radius + eps,
            Outline::Rect { rect } => crate::in_rect(at, *rect, eps),
        }
    }

    fn valid(&self) -> bool {
        let finite = match self {
            Outline::Circle { center, radius } => valid_point(*center) && radius.is_finite(),
            Outline::Rect { rect } => rect.iter().all(|v| v.is_finite()),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Depth>,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

/// An area or volume item's shapes on one sheet.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AreaRow {
    pub item: u64,
    pub sheet: u64,
    pub shapes: usize,
    /// Area on the sheet, in square points.
    pub points2: f64,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub version: u32,
    /// The unit lengths are reported in.
    pub unit: Unit,
    #[serde(default)]
    pub sheets: Vec<Sheet>,
    #[serde(default)]
    pub items: Vec<Item>,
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
        for item in &mut self.items {
            match &mut item.kind {
                ItemKind::Count(c) => c.marks.retain(|m| m.sheet != id),
                ItemKind::Length(l) => l.runs.retain(|r| r.sheet != id),
                ItemKind::Area(a) | ItemKind::Volume(a) => a.shapes.retain(|s| s.sheet != id),
            }
        }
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
        for hit in hits {
            if !valid_point(hit.center) || manual.iter().any(|p| dist(*p, hit.center) <= radius) {
                continue;
            }
            c.marks.push(Mark {
                id: next,
                sheet,
                at: hit.center,
                rect: Some(hit.rect),
                auto: true,
                excluded: was_excluded.iter().any(|p| dist(*p, hit.center) <= radius),
            });
            next += 1;
        }
        self.next_id = next;
        Ok(())
    }

    /// The mark of `item` under `at` on `sheet`: inside its box, or within `radius` of it.
    pub fn mark_at(&self, item: u64, sheet: u64, at: Point, radius: f64) -> Option<&Mark> {
        let c = self.item(item)?.count()?;
        c.marks
            .iter()
            .filter(|m| m.sheet == sheet)
            .filter(|m| {
                dist(m.at, at) <= radius
                    || m.rect
                        .is_some_and(|r| crate::in_rect(at, r, radius.min(2.0)))
            })
            .min_by(|a, b| dist(a.at, at).total_cmp(&dist(b.at, at)))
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
            depth,
        });
        Ok(id)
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
                if s.sheet == sheet
                    && s.outline.contains(at, eps)
                    && best.is_none_or(|(b, _, _)| area < b)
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
        let area = shape.outline.area() * k * k;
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

    /// Counts and lengths by item and sheet, in item then sheet order. Sheets with nothing on
    /// them for an item are left out.
    pub fn summary(&self) -> Summary {
        let mut out = Summary {
            unit: Some(self.unit),
            ..Summary::default()
        };
        for item in &self.items {
            for sheet in &self.sheets {
                match &item.kind {
                    ItemKind::Count(c) => {
                        let marks = c.marks.iter().filter(|m| m.sheet == sheet.id);
                        let (mut found, mut added, mut excluded) = (0, 0, 0);
                        for m in marks {
                            match (m.auto, m.excluded) {
                                (_, true) => excluded += 1,
                                (true, false) => found += 1,
                                (false, false) => added += 1,
                            }
                        }
                        if found + added + excluded > 0 {
                            out.counts.push(CountRow {
                                item: item.id,
                                sheet: sheet.id,
                                found,
                                added,
                                excluded,
                                total: found + added,
                            });
                        }
                    }
                    ItemKind::Area(a) | ItemKind::Volume(a) => {
                        let shapes: Vec<&Shape> =
                            a.shapes.iter().filter(|s| s.sheet == sheet.id).collect();
                        if shapes.is_empty() {
                            continue;
                        }
                        out.areas.push(AreaRow {
                            item: item.id,
                            sheet: sheet.id,
                            shapes: shapes.len(),
                            points2: shapes.iter().map(|s| s.outline.area()).sum(),
                            volume: item.what() == Kind::Volume,
                            quantity: shapes.iter().map(|s| self.quantity(s)).sum(),
                        });
                    }
                    ItemKind::Length(l) => {
                        let runs: Vec<&Run> =
                            l.runs.iter().filter(|r| r.sheet == sheet.id).collect();
                        if runs.is_empty() {
                            continue;
                        }
                        let points: f64 = runs.iter().map(|r| r.length()).sum();
                        out.lengths.push(LengthRow {
                            item: item.id,
                            sheet: sheet.id,
                            runs: runs.len(),
                            points,
                            length: self.real(sheet.id, points),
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
        let mut out = String::from("item,type,drawing,quantity,unit,found,added,excluded,note\n");
        let sheet_name = |id: u64| self.sheet(id).map_or(String::new(), |s| s.name.clone());
        for item in &self.items {
            let name = csv_field(&item.name);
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
                    "{},{},{},{row}\n",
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
                    "{},{},{},{quantity:.2},{unit},{note}\n",
                    csv_field(&run.name),
                    csv_field(&item.name),
                    csv_field(&sheet_name(run.sheet)),
                ));
            }
        }
        if !named.is_empty() {
            out.push_str("\nmeasurement,item,drawing,quantity,unit,note\n");
            out.push_str(&named);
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
            }
        }
        let text =
            serde_json::to_string_pretty(&copy).map_err(|e| TakeoffError::Job(e.to_string()))?;
        std::fs::write(path, text).map_err(|source| TakeoffError::Io {
            path: path.display().to_string(),
            source,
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
            }
        }
        // Ids are trusted nowhere: make sure new ones can't collide with loaded ones.
        let used = job
            .sheets
            .iter()
            .map(|s| s.id)
            .chain(job.items.iter().map(|i| i.id))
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
