//! The takeoff viewer: open a set of drawings, count symbols, correct the counts by hand, set
//! each sheet's scale and measure runs. All takeoff logic lives in the `takeoff` crate; this
//! crate shows pages (rendered by PdfCraft's renderer) and turns clicks into edits of the job.

pub mod ai;
#[cfg(unix)]
mod ai_find;
mod ai_image;
mod ai_job;
mod ai_read;
mod ai_tools;
pub mod bars;
mod canvas;
pub mod files;
pub mod keys;
#[cfg(target_os = "macos")]
pub mod mac;
mod panels;
pub mod theme;
pub mod touch;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

use pdfcraft_render::{RenderConfig, RenderPool};
use takeoff::{
    Document, Page, Point, Rect,
    columns::{Duplicate, GridLine, Gridded, columns, duplicates},
    discover::discover,
    job::{
        AreaRow, CountRow, Job, Kind, LengthRow, MarkEdit, Outline, RegionKind, ScaleSource,
        Summary, Symbol, TextQuery,
    },
    revise::Diff,
    runs::{RunIndex, TraceOptions, lines, polylines},
    scale::Unit,
    snap::Snapper,
    symbol::{Hit, MatchOptions, PageIndex, Rotation, Template, find, template_from_region},
};

pub use canvas::View;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Pan, and select a measured run to delete it.
    Select,
    /// Drag a box around a symbol to count it on every sheet.
    Symbol,
    /// Click to add a missed symbol or to remove a counted one; drag a highlight to move it.
    Count,
    /// Click along a run to measure it.
    Measure,
    /// Click a line to take its connected run.
    Trace,
    /// Click two points a known distance apart to set the sheet's scale.
    Calibrate,
    /// Drag a box that is a zone, or that says where symbols are counted.
    Region,
}

impl Tool {
    pub const ALL: [Tool; 7] = [
        Tool::Select,
        Tool::Symbol,
        Tool::Count,
        Tool::Measure,
        Tool::Trace,
        Tool::Calibrate,
        Tool::Region,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Symbol => "Pick symbol",
            Tool::Count => "Add / remove",
            Tool::Measure => "Measure",
            Tool::Trace => "Trace run",
            Tool::Calibrate => "Calibrate",
            Tool::Region => "Regions",
        }
    }

    /// What its key is set as.
    pub fn action(self) -> keys::Action {
        match self {
            Tool::Select => keys::Action::Select,
            Tool::Symbol => keys::Action::PickSymbol,
            Tool::Count => keys::Action::Count,
            Tool::Measure => keys::Action::Line,
            Tool::Trace => keys::Action::Trace,
            Tool::Calibrate => keys::Action::Calibrate,
            Tool::Region => keys::Action::Regions,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => {
                "Drag to pan, scroll to zoom. Click a measured run to select it; Delete removes it."
            }
            Tool::Symbol => {
                "Drag a box tightly around one symbol. It is then counted on every sheet."
            }
            Tool::Count => {
                "Click a missed symbol to add it. Click a counted symbol to remove it from the count. Drag a highlight to move it."
            }
            Tool::Measure => {
                "Click along the run. To finish: double-click, click the last point again, press Enter or choose Finish. Backspace undoes a point, Esc cancels."
            }
            Tool::Trace => {
                "Click a line: the whole connected run it belongs to is measured for you. Needs real lines in the PDF; where nothing is picked up, use Measure."
            }
            Tool::Calibrate => {
                "Click the two ends of a known distance (a dimension or the scale bar), then type its real length."
            }
            Tool::Region => RegionDraw::Zone.hint(),
        }
    }
}

/// What a box dragged with the Regions tool becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionDraw {
    Zone,
    Exclude,
    Only,
}

impl RegionDraw {
    pub const ALL: [RegionDraw; 3] = [RegionDraw::Zone, RegionDraw::Exclude, RegionDraw::Only];

    pub fn label(self) -> &'static str {
        match self {
            RegionDraw::Zone => "Zone…",
            RegionDraw::Exclude => "Don't count here",
            RegionDraw::Only => "Count only here",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            RegionDraw::Zone => {
                "Drag a box around part of the sheet and name it: what is inside is reported under that zone. With Select, click a region and press Delete to remove it."
            }
            RegionDraw::Exclude => {
                "Drag a box around what must not be counted, such as the symbol legend. Symbols found inside are left out of every count."
            }
            RegionDraw::Only => {
                "Drag a box around the part of the sheet to count. Symbols found outside it are left out of every count."
            }
        }
    }
}

/// A shape an area or volume is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Polygon,
    Circle,
    Rectangle,
    Square,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 4] = [
        ShapeKind::Polygon,
        ShapeKind::Rectangle,
        ShapeKind::Square,
        ShapeKind::Circle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Polygon => "Polygon",
            ShapeKind::Circle => "Circle",
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::Square => "Square",
        }
    }
}

/// What the Measure tool draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A run, clicked along: a length.
    Line,
    Area(ShapeKind),
    /// An area with a height or depth, asked for when the shape is drawn.
    Volume(ShapeKind),
    /// An opening taken out of the area or volume it is drawn in.
    Cutout(ShapeKind),
}

impl Mode {
    /// The kind of item this mode adds to.
    pub fn kind(self) -> Kind {
        match self {
            Mode::Line => Kind::Length,
            Mode::Area(_) | Mode::Cutout(_) => Kind::Area,
            Mode::Volume(_) => Kind::Volume,
        }
    }

    pub fn shape(self) -> Option<ShapeKind> {
        match self {
            Mode::Line => None,
            Mode::Area(s) | Mode::Volume(s) | Mode::Cutout(s) => Some(s),
        }
    }

    /// Whether this mode is drawn by clicking corner after corner.
    pub fn polygon(self) -> bool {
        self.shape() == Some(ShapeKind::Polygon)
    }

    pub fn label(self) -> String {
        match self {
            Mode::Line => "Measure: line".to_string(),
            Mode::Area(s) => format!("Measure: area, {}", s.label().to_lowercase()),
            Mode::Volume(s) => format!("Measure: volume, {}", s.label().to_lowercase()),
            Mode::Cutout(s) => format!("Measure: cut-out, {}", s.label().to_lowercase()),
        }
    }

    pub fn hint(self) -> &'static str {
        let shape = match self {
            Mode::Line => return Tool::Measure.hint(),
            Mode::Cutout(ShapeKind::Polygon) => {
                return "Click the corners of the opening, inside the area it is cut out of. To finish: click the first corner again, double-click, or press Enter. Esc cancels.";
            }
            Mode::Cutout(_) => {
                return "Draw the opening inside the area it is cut out of: its area is taken off. Esc cancels.";
            }
            Mode::Area(s) | Mode::Volume(s) => s,
        };
        match (shape, matches!(self, Mode::Volume(_))) {
            (ShapeKind::Polygon, false) => {
                "Click the corners of the area, one after another. To finish: click the first corner again, double-click, or press Enter. Backspace undoes a corner, Esc cancels."
            }
            (ShapeKind::Polygon, true) => {
                "Click the corners of the area, then finish (click the first corner again, double-click or Enter); you are then asked for the height or depth."
            }
            (ShapeKind::Circle, false) => {
                "Click the centre of the circle, then its edge (or drag from centre to edge). Esc cancels."
            }
            (ShapeKind::Circle, true) => {
                "Click the centre of the circle, then its edge; you are then asked for the height or depth. Esc cancels."
            }
            (ShapeKind::Rectangle, false) => {
                "Click one corner of the rectangle, then the opposite corner (or drag between them). Esc cancels."
            }
            (ShapeKind::Rectangle, true) => {
                "Click one corner of the rectangle, then the opposite corner; you are then asked for the height or depth. Esc cancels."
            }
            (ShapeKind::Square, false) => {
                "Click one corner of the square, then drag or click to set its size. Esc cancels."
            }
            (ShapeKind::Square, true) => {
                "Click one corner of the square, then click to set its size; you are then asked for the height or depth. Esc cancels."
            }
        }
    }
}

/// The outline drawn from a first point `a` to a second point `b`: a circle from its centre to
/// its edge, a rectangle between opposite corners, or a square from one corner.
pub fn outline(shape: ShapeKind, a: Point, b: Point) -> Outline {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    match shape {
        // A polygon is clicked corner by corner; between two points it is their box.
        ShapeKind::Polygon => outline(ShapeKind::Rectangle, a, b),
        ShapeKind::Circle => Outline::Circle {
            center: a,
            radius: dx.hypot(dy),
        },
        ShapeKind::Rectangle => Outline::Rect {
            rect: [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ],
        },
        ShapeKind::Square => {
            let side = dx.abs().max(dy.abs());
            let c = [
                a[0] + if dx < 0.0 { -side } else { side },
                a[1] + if dy < 0.0 { -side } else { side },
            ];
            outline(ShapeKind::Rectangle, a, c)
        }
    }
}

/// An area or volume for display: `120.00 sq ft`, `45.00 cu ft`.
pub fn fmt_quantity(v: f64, unit: Unit, volume: bool) -> String {
    format!(
        "{v:.2} {} {}",
        if volume { "cu" } else { "sq" },
        unit.name()
    )
}

/// Which sheets a scale applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Sheet,
    File,
    All,
}

pub enum Dialog {
    /// The two points are picked; waiting for the real distance.
    Calibrate {
        a: Point,
        b: Point,
        text: String,
        scope: Scope,
    },
    /// Repeated symbols were found; waiting for the user to choose which to count.
    /// `left_out` are the sheets the search left out as too large to search together: symbols
    /// added from this list are counted on them afterwards.
    Found {
        list: Vec<FoundSymbol>,
        left_out: Vec<u64>,
    },
    /// A volume's shape is drawn; waiting for its height or depth.
    Depth { outline: Outline, text: String },
    /// A zone is being named: a box just drawn, or a whole sheet.
    Zone { target: ZoneTarget, text: String },
    /// A revised drawing was picked for a sheet; waiting for which page and how far to apply.
    Revise {
        sheet: u64,
        file: PathBuf,
        pages: usize,
        /// One-based, as typed.
        page: usize,
        /// Replace every sheet of the same old PDF with the same page of the new one.
        all: bool,
    },
    /// Text to count is being typed.
    Text { text: String, whole_word: bool },
    /// Sheet numbers were read from the title blocks; waiting for which to use.
    Names { list: Vec<SheetName> },
    /// Parts of sheets drawn on two sheets were found from the column lines; waiting for which
    /// to leave out of the count.
    Overlaps { list: Vec<OverlapOffer> },
    /// Tags were found written on the sheets; waiting for which to count.
    Tags { list: Vec<TagOffer> },
    /// The window was asked to close with unsaved changes.
    ConfirmClose,
    /// Another takeoff is to be opened over unsaved changes.
    ConfirmOpen { path: PathBuf },
}

/// A tag found written on the sheets, offered as a count.
#[derive(Clone, Debug, PartialEq)]
pub struct TagOffer {
    pub text: String,
    /// How many times it is written, and on how many sheets.
    pub count: usize,
    pub sheets: usize,
    /// Ticked to be added as a count item.
    pub add: bool,
}

/// What a zone name being typed is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoneTarget {
    Sheet(u64),
    Rect(Rect),
}

/// A sheet number read from a title block, offered as the sheet's name.
pub struct SheetName {
    pub sheet: u64,
    pub old: String,
    pub new: String,
    pub apply: bool,
}

/// Part of a sheet that another sheet also shows, offered as a "don't count here" region.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlapOffer {
    pub found: Duplicate,
    pub apply: bool,
}

impl OverlapOffer {
    /// The grid lines that bound it: `3–4 × A–C`.
    pub fn grids(&self) -> String {
        let o = &self.found.overlap;
        format!(
            "{}–{} × {}–{}",
            o.across[0], o.across[1], o.down[0], o.down[1]
        )
    }
}

/// What an inline name edit is renaming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Item(u64),
    Sheet(u64),
}

/// A name being typed in a list row.
pub struct Rename {
    pub what: Named,
    pub text: String,
    /// The field has yet to take the keyboard.
    focus: bool,
}

/// A repeated symbol the finder suggests counting.
#[derive(Clone)]
pub struct FoundSymbol {
    /// The sheet and box of the copy it was taken from.
    pub sheet: u64,
    pub rect: Rect,
    pub template: Template,
    /// A number that tells it from the others found with it.
    pub id: usize,
    /// Where it was found: sheet and hits.
    pub hits: Vec<(u64, Vec<Hit>)>,
    /// Copies drawn slightly differently on some sheets, which counting again would not find
    /// for itself: sheet and hits. They are added as marks of their own, so they stay.
    pub extra: Vec<(u64, Vec<Hit>)>,
    /// Copies that are part of a bigger found symbol: sheet, hit, and that symbol's `id`.
    /// They are this symbol's only if the bigger one is not added.
    pub inside: Vec<(u64, Hit, usize)>,
    /// Ticked to be added as a count item.
    pub add: bool,
}

impl FoundSymbol {
    /// The copies that are this symbol's own when every bigger symbol is added too.
    pub fn count(&self) -> usize {
        self.hits.iter().chain(&self.extra).map(|h| h.1.len()).sum()
    }

    /// The copies it will be added with, given the symbols (by `id`) being added: copies that
    /// are part of a bigger symbol count here when that symbol is left out.
    pub fn count_given(&self, wanted: &HashSet<usize>) -> usize {
        let loose = self
            .inside
            .iter()
            .filter(|i| !wanted.contains(&i.2))
            .count();
        self.count() + loose
    }

    pub fn sheets(&self) -> usize {
        self.hits.iter().filter(|h| !h.1.is_empty()).count()
    }
}

pub use takeoff::job::GroupBy;

/// How the takeoff list is shown: what is filtered out of it, how it is grouped, and whether
/// it is in a window of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListView {
    /// Only items whose name or group has this in it.
    pub filter: String,
    /// Only items of this kind.
    pub kind: Option<Kind>,
    /// Only items with something on the sheet on screen.
    pub on_sheet: bool,
    pub group_by: GroupBy,
    /// Shown in a window of its own instead of at the side.
    pub popped: bool,
}

impl ListView {
    /// What is kept with the takeoff: everything but where the list's window is.
    fn layout(&self) -> takeoff::job::ListLayout {
        takeoff::job::ListLayout {
            filter: self.filter.trim().to_string(),
            kind: self.kind,
            on_sheet: self.on_sheet,
            group_by: self.group_by,
        }
    }

    /// Show the list as a takeoff was saved with it.
    fn restore(&mut self, layout: &takeoff::job::ListLayout) {
        self.filter = layout.filter.clone();
        self.kind = layout.kind;
        self.on_sheet = layout.on_sheet;
        self.group_by = layout.group_by;
    }

    /// Whether anything is filtered out.
    pub fn filtering(&self) -> bool {
        !self.filter.trim().is_empty() || self.kind.is_some() || self.on_sheet
    }
}

/// How symbols are matched unless the user changes it on the item.
const TOLERANCE: f64 = 0.6;
const MIN_SCORE: f64 = 0.9;
/// The most tags the tag finder suggests at once.
const TAG_LIMIT: usize = 300;
/// The most symbols the finder suggests at once.
const FIND_LIMIT: usize = 60;

/// A page ready for takeoff.
#[derive(Clone)]
pub struct Loaded {
    pub page: Arc<Page>,
    pub snapper: Arc<Snapper>,
    /// The index Trace searches, built the first time it is needed and kept.
    runs: Arc<std::sync::OnceLock<Arc<takeoff::grid::SegGrid>>>,
    /// The file and page this was read from: a sheet can be given a revision.
    source: (PathBuf, usize),
    /// The scales written on the sheet, as the scale field takes them.
    pub scales: Vec<String>,
}

/// A state the job can be put back to.
struct Step {
    job: Job,
    /// Count items that were still being counted: their hits in `job` are not complete, so
    /// they are counted again when it is restored.
    counting: Vec<u64>,
}

/// A count in progress.
struct Counting {
    generation: u64,
    /// Sheets still to come.
    left: usize,
    /// Sheets that could not be searched.
    failed: usize,
}

/// What a count item is searched for.
enum Search {
    Symbol(Symbol),
    Text(TextQuery),
}

struct Doc {
    pool: RenderPool,
    bytes: Arc<Vec<u8>>,
    /// Renderers for the sharp tiles of the sheet on screen, one thread each; started when the
    /// first tile is wanted and let go when another drawing is shown.
    lanes: Vec<Lane>,
    /// The renderer for what is under the magnifier, started when it is first held up.
    lens: Option<RenderPool>,
}

/// One tile renderer and the tile it is busy with: (level tag, column, row).
struct Lane {
    pool: RenderPool,
    job: Option<(u64, u32, u32)>,
}

enum Msg {
    Page {
        sheet: u64,
        source: (PathBuf, usize),
        result: Result<Loaded, String>,
    },
    Diff {
        sheet: u64,
        /// The drawing compared and the one it replaced.
        key: DiffKey,
        result: Result<Diff, String>,
    },
    Names {
        generation: u64,
        skipped: usize,
        result: Result<Vec<SheetName>, String>,
    },
    Tags {
        generation: u64,
        skipped: usize,
        found: Vec<takeoff::text::Tag>,
    },
    Overlaps {
        generation: u64,
        /// Sheets that could not be read, and sheets with no column grid that could be read.
        skipped: usize,
        gridless: usize,
        found: Vec<Duplicate>,
    },
    Hits {
        item: u64,
        sheet: u64,
        generation: u64,
        result: Result<Vec<Hit>, String>,
    },
    Found {
        generation: u64,
        /// Sheets that could not be read and were left out.
        skipped: usize,
        /// Sheets too large to search together with the rest, and left out.
        left_out: Vec<u64>,
        result: Result<Vec<FoundSymbol>, String>,
    },
    /// Work for the assistant finished on another thread: what is left to do with the app.
    Ai(Box<dyn FnOnce(&mut App) + Send>),
}

/// A sheet to read: its id, file and page, and the page if it is in memory already.
type SheetTask = (u64, PathBuf, usize, Option<Arc<Page>>);

/// How many segments the search for repeated symbols reads in all. It compares every sheet
/// with every other, so all of them are in memory together; a large sheet can be millions of
/// segments, and a whole set of them would not fit.
const FIND_BUDGET: usize = 24_000_000;

/// What a search for repeated symbols gives: how many sheets could not be read, the sheets
/// left out because the set was too large to search together, and what was found on the rest.
pub(crate) type SymbolSearch = (usize, Vec<u64>, Result<Vec<FoundSymbol>, String>);

/// Look through sheets for symbols that repeat. Sheets are read in order until the next would
/// pass [`FIND_BUDGET`] (the first is always read); the rest are left out and returned, for
/// symbols added from the search to be counted on them afterwards.
fn search_symbols(tasks: Vec<SheetTask>) -> SymbolSearch {
    // A sheet that can't be read is left out and reported, not a reason to find nothing.
    let mut open: HashMap<PathBuf, Option<Document>> = HashMap::new();
    let mut pages: Vec<(u64, Arc<Page>)> = Vec::new();
    let mut skipped = 0;
    let mut segments = 0;
    let mut left_out = Vec::new();
    let mut tasks = tasks.into_iter();
    while let Some((sheet, file, index, cached)) = tasks.next() {
        let page = cached.or_else(|| {
            let doc = open
                .entry(file.clone())
                .or_insert_with(|| takeoff::open(&file).ok());
            let page = takeoff::extract_page(doc.as_ref()?, index).ok()?;
            Some(Arc::new(page))
        });
        match page {
            Some(page) if !pages.is_empty() && segments + page.segments.len() > FIND_BUDGET => {
                left_out.push(sheet);
                left_out.extend(tasks.by_ref().map(|t| t.0));
            }
            Some(page) => {
                segments += page.segments.len();
                pages.push((sheet, page));
            }
            None => skipped += 1,
        }
    }
    drop(open);
    let refs: Vec<&Page> = pages.iter().map(|p| p.1.as_ref()).collect();
    let options = MatchOptions {
        tolerance: TOLERANCE,
        min_score: MIN_SCORE,
        rotation: Rotation::Any,
        mirror: false,
        max_clutter: None,
    };
    let sheets = |per_page: Vec<Vec<Hit>>| -> Vec<(u64, Vec<Hit>)> {
        pages.iter().map(|p| p.0).zip(per_page).collect()
    };
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        discover(&refs, &options, FIND_LIMIT)
    }));
    let result = match found {
        Ok(list) => Ok(list
            .into_iter()
            .map(|d| FoundSymbol {
                sheet: pages[d.page].0,
                rect: d.rect,
                template: d.template,
                id: d.id,
                hits: sheets(d.hits),
                extra: sheets(d.extra),
                inside: pages
                    .iter()
                    .map(|p| p.0)
                    .zip(d.inside)
                    .flat_map(|(sheet, part)| {
                        part.into_iter()
                            .map(move |(hit, owner)| (sheet, hit, owner))
                    })
                    .collect(),
                add: true,
            })
            .collect()),
        Err(_) => Err("the search stopped unexpectedly".to_string()),
    };
    let result = if pages.is_empty() {
        Err("none of the sheets could be read".to_string())
    } else {
        result
    };
    (skipped, left_out, result)
}

type DiffKey = ((PathBuf, usize), (PathBuf, usize));

/// Extracted pages kept in memory; large sheets hold millions of segments.
const PAGE_CACHE: usize = 4;
const UNDO_LIMIT: usize = 100;
/// Where the dark-sheet preference is kept between runs.
pub const DARK_KEY: &str = "dark-sheet";
/// The name the chosen keys are remembered under between runs.
pub const KEYS_KEY: &str = "keys";
/// The name the choice of who draws (pencil or fingers) is remembered under.
pub const PENCIL_KEY: &str = "pencil";
/// The name the toolbars' places are remembered under.
pub const BARS_KEY: &str = "toolbars";
/// A screen that is touched and narrower than this, in points, is laid out as a phone's.
pub const COMPACT: f32 = 700.0;
/// The name the size of the words is remembered under.
pub const TEXT_KEY: &str = "text-size";
/// The name keeping the files in iCloud Drive is remembered under.
pub const CLOUD_KEY: &str = "icloud";
/// What a takeoff's file is called after its name where the app keeps its own folder: a kind
/// of file of this app's own, which the system can then send to it. Elsewhere it is `json`,
/// and either is opened anywhere.
pub const TAKEOFF_EXTENSION: &str = "stubup";

/// Whether a file is a takeoff, by its name.
pub fn is_takeoff(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case(TAKEOFF_EXTENSION)
    })
}

/// How large the words are on a screen that is touched.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextSize {
    Small,
    #[default]
    Standard,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Standard, TextSize::Large];

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Standard => "Standard",
            TextSize::Large => "Large",
        }
    }

    /// The size of ordinary words, in points.
    fn points(self) -> f32 {
        match self {
            TextSize::Small => 15.0,
            TextSize::Standard => 17.0,
            TextSize::Large => 20.0,
        }
    }

    pub fn from_text(text: &str) -> TextSize {
        TextSize::ALL
            .into_iter()
            .find(|s| s.label() == text)
            .unwrap_or_default()
    }
}

pub struct App {
    pub job: Job,
    pub job_path: Option<PathBuf>,
    /// The takeoff was saved to `job_path` in this session, so its folder is the user's own
    /// choice: one only opened may be a bid package that came with its own instructions.
    pub(crate) saved_here: bool,
    pub dirty: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Changes whenever the job is replaced or an edit is recorded: see [`App::tweaked`].
    epoch: u64,
    /// Changes whenever the job may have changed in any way, for [`App::summary`]: an edit, an
    /// undo, a takeoff opened, found symbols coming in, a value dragged in a panel.
    revision: u64,
    /// The job's quantities as they were at a revision, kept until it changes: the takeoff
    /// list shows them every frame.
    totals: Option<(u64, Arc<Totals>)>,
    /// The window title last set, so it is only set again when it changes: setting it makes
    /// the window draw again.
    title_shown: Option<String>,
    /// Count items whose settings changed and are to be counted again once the change is
    /// finished (a drag released, typing stopped).
    pub(crate) stale: HashSet<u64>,
    /// Dialogs waiting for the one on screen to be answered.
    waiting: VecDeque<Dialog>,

    docs: HashMap<PathBuf, Doc>,
    pages: HashMap<u64, Loaded>,
    page_order: VecDeque<u64>,
    loading: HashSet<u64>,
    page_errors: HashMap<u64, String>,

    /// The sheet on screen.
    pub current: Option<u64>,
    /// The item that clicks apply to.
    pub active: Option<u64>,
    pub tool: Tool,
    /// What the Measure tool draws.
    pub mode: Mode,
    /// The height or depth typed last, offered again for the next volume.
    depth_text: String,
    pub view: View,
    /// Trace tool: take every line of the clicked line's style on the sheet, not just the
    /// connected run.
    pub trace_whole_style: bool,

    /// Points of the measurement being drawn.
    pub measure: Vec<Point>,
    /// Points picked so far with the calibrate tool.
    pub calibrate: Vec<Point>,
    pub dialog: Option<Dialog>,
    /// The selected run: `(item, run)`.
    pub selected: Option<(u64, u64)>,
    pub status: String,
    /// The counted mark being dragged with Add / remove: its id, and where it was grabbed
    /// relative to its centre.
    pub moving: Option<(u64, Point)>,
    /// The name being edited in the sheet or takeoff list, if any.
    pub rename: Option<Rename>,
    /// Show sheets light-on-dark.
    pub dark: bool,
    /// The keys chosen for what can be done from the keyboard.
    pub keys: keys::Keys,
    /// Where the toolbars are, and the one being dragged to a new place.
    pub bars: bars::Bars,
    pub bar_move: bars::Moving,
    /// The settings window is open.
    pub settings_open: bool,
    /// The key being chosen in it: the action, and which of its two keys.
    pub choosing: Option<(keys::Action, usize)>,
    /// What the last choice of a key did to another, or why it was refused.
    pub(crate) keys_note: String,
    scale_text: String,
    scale_text_for: Option<u64>,
    allow_close: bool,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Count searches in flight: item → (generation, sheets still to come).
    counting: HashMap<u64, Counting>,
    generation: u64,
    /// The symbol search in flight, by generation.
    finding: Option<u64>,
    /// The reading of sheet numbers in flight, by generation.
    naming: Option<u64>,
    /// The search for parts drawn on two sheets that is running, by generation.
    overlapping: Option<u64>,
    /// The search for tags that is running, by its generation.
    tagging: Option<u64>,
    /// What the Regions tool draws.
    pub region: RegionDraw,
    /// The region selected with Select.
    pub selected_region: Option<u64>,
    /// What changed on revised sheets, by sheet.
    diffs: HashMap<u64, (DiffKey, Arc<Diff>)>,
    diffing: HashSet<u64>,
    /// Sheets whose comparison failed: not tried again until the sheet changes.
    diff_failed: HashSet<u64>,
    /// A run of direct edits in the panels (a dragged value, a typed name) that is one undo
    /// step and already on the undo stack.
    tweaking: bool,
    /// Draw what a revision changed over the sheet.
    pub show_changes: bool,
    /// How the takeoff list is filtered, grouped and placed.
    pub list: ListView,
    /// The assistant panel and its session.
    pub ai: ai::Assistant,
    ctx: Option<egui::Context>,
    /// What this computer is like: where files are, touch, what is left out.
    pub platform: Platform,
    /// The app's own file browser, when it is open on a question.
    pub browser: Option<files::Browser>,
    /// What is touching the screen.
    pub touch: touch::Touch,
    /// Lines are kept square, and snapping is off, without a key held: buttons where there
    /// is no keyboard.
    pub sticky_square: bool,
    pub sticky_no_snap: bool,
    /// The lists at the sides are shown (they can be put away where room is short).
    pub show_sheets: bool,
    pub show_list: bool,
    /// Since when the takeoff has had changes that are not saved (the window's clock), and
    /// whether the window was in front last frame.
    unsaved_since: Option<f64>,
    in_front: bool,
    /// The app's own file of what is remembered between runs, where it keeps one.
    settings: Option<SettingsFile>,
    /// The window was narrow last frame (a tablet held upright).
    narrow: bool,
    /// The system's own picker and its sheet for handing files on, where it has them.
    pub system: Option<Box<dyn files::System>>,
    /// What the system's picker is open for.
    pub(crate) picking: Option<files::Ask>,
    /// The choice of what to share is open, and where on the screen it was asked for.
    pub share_open: bool,
    pub(crate) share_from: egui::Rect,
    /// The sheet's scale is being set in a window of its own (a screen that is touched).
    pub scale_open: bool,
    /// How large the words are, where things are sized for fingers.
    pub text_size: TextSize,
    /// The tool that was in hand before the pencil's tap chose Select.
    tool_before: Option<Tool>,
    /// A count of another item was tapped while counting: which to go on with is asked.
    pub offer: Option<Offer>,
    /// The tools are offered beside the pencil, which was squeezed: where on the screen.
    pub palette: Option<egui::Pos2>,
    /// The app's files are kept in iCloud Drive, where the system offers it; whether it
    /// does; and the folder on the device that they are kept in otherwise.
    pub in_cloud: bool,
    pub cloud_there: bool,
    pub(crate) home: Option<PathBuf>,
    /// The screen is narrow (a phone, or a slice of a tablet's): one row of buttons at the
    /// top, the tools at the bottom, and the lists over the lower half of the sheet.
    pub compact: bool,
}

/// A tap with Add / remove on a count that is another item's: nothing is changed until it
/// is said which item is meant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    /// The item whose count was tapped.
    pub item: u64,
    pub sheet: u64,
    /// Where, on the sheet and on the screen.
    pub at: Point,
    pub pos: egui::Pos2,
}

/// What the computer the window is on is like. A desktop to begin with.
#[derive(Clone, Debug, PartialEq)]
pub struct Platform {
    /// Files are kept in this one folder and chosen in the app's own browser (a tablet: the
    /// app's folder, which the Files app shows). `None`: anywhere, through the system's dialogs.
    pub folder: Option<PathBuf>,
    /// Fingers or a pencil on the screen, not a mouse: larger things to press, gestures, and
    /// buttons for what the keyboard does.
    pub touch: bool,
    /// Claude Code can be run here, so the Claude panel is offered.
    pub claude: bool,
    /// The takeoff list can be put in a window of its own.
    pub popout: bool,
    /// Sharp tiles kept per sheet, at most (four bytes a pixel, 1536 pixels square: 9 MB each).
    pub tile_limit: usize,
    /// Tile renderers running at once, at most.
    pub lanes: usize,
    /// The takeoff is saved by itself this many seconds after a change, and when the app is
    /// left: where an app in the background can be closed without being asked.
    pub autosave: Option<f64>,
}

impl Platform {
    pub fn desktop() -> Platform {
        Platform {
            folder: None,
            touch: false,
            claude: true,
            popout: true,
            tile_limit: 27,
            lanes: 8,
            autosave: None,
        }
    }

    /// What a new takeoff's file is called after its name.
    pub fn takeoff_extension(&self) -> &'static str {
        if self.folder.is_some() {
            TAKEOFF_EXTENSION
        } else {
            "json"
        }
    }

    /// A tablet, with its files in `folder`: less memory, no other windows or programs.
    pub fn tablet(folder: PathBuf) -> Platform {
        Platform {
            folder: Some(folder),
            touch: true,
            claude: false,
            popout: false,
            tile_limit: 9,
            lanes: 3,
            autosave: Some(20.0),
        }
    }
}

/// What is remembered between runs, kept in a file of the app's own: where the window's
/// usual store has nowhere to put it (an iPad).
pub struct SettingsFile {
    path: PathBuf,
    values: std::collections::BTreeMap<String, String>,
    changed: bool,
}

impl SettingsFile {
    /// What the file holds; nothing when it is not there or can't be read.
    pub fn open(path: PathBuf) -> SettingsFile {
        let values = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        SettingsFile {
            path,
            values,
            changed: false,
        }
    }
}

impl eframe::Storage for SettingsFile {
    fn get_string(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_string(), value);
            self.changed = true;
        }
    }

    fn remove_string(&mut self, key: &str) {
        self.changed |= self.values.remove(key).is_some();
    }

    fn flush(&mut self) {
        if !self.changed {
            return;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.values)
            && std::fs::write(&self.path, text).is_ok()
        {
            self.changed = false;
        }
    }
}

/// A file that is not where a takeoff says, looked for where it may have gone: beside the
/// takeoff, or in the app's folder under the end of its path (its own folder and name at the
/// least, so that another job's drawing of the same name is not taken for it).
fn refind(folder: &Path, beside: Option<&Path>, file: &Path) -> Option<PathBuf> {
    if file.exists() {
        return None;
    }
    let parts: Vec<_> = file.components().collect();
    let under = (1..parts.len().saturating_sub(1))
        .map(|skip| folder.join(parts[skip..].iter().collect::<PathBuf>()))
        .find(|p| p.is_file());
    under.or_else(|| {
        let here = beside?.join(file.file_name()?);
        here.is_file().then_some(here)
    })
}

/// A name in `dir` that nothing has yet: `stem.ext`, or `stem (2).ext` and so on.
pub(crate) fn fresh_name(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem}.{extension}")),
            n => dir.join(format!("{stem} ({n}).{extension}")),
        })
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{stem}.{extension}")))
}

/// Today's date (UTC), as `2026-12-11`.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    civil((secs / 86_400) as i64)
}

/// The date of a day counted from 1970-01-01.
fn civil(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

fn sheet_name(file: &Path, page: usize, pages: usize) -> String {
    let stem = file.file_stem().map_or_else(
        || "drawing".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    if pages > 1 {
        format!("{stem} p{}", page + 1)
    } else {
        stem
    }
}

/// A page read only for its text, with its linework let go: every sheet of a set is held
/// at once for a search across them, and a sheet's linework can be millions of segments.
pub(crate) fn text_only(page: Page) -> Page {
    Page {
        segments: Vec::new(),
        ..page
    }
}

/// A number of things in words: "1 sheet", "2 sheets". The words used take a plain s.
pub(crate) fn count(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// A length for display: `12.5 ft`.
pub fn fmt_length(v: f64, unit: Unit) -> String {
    let digits = match unit {
        Unit::Mm => 0,
        Unit::In | Unit::Cm => 1,
        Unit::Ft | Unit::M => 2,
    };
    format!("{v:.digits$} {}", unit.name())
}

impl App {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        App {
            job: Job::new(),
            job_path: None,
            saved_here: false,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            docs: HashMap::new(),
            pages: HashMap::new(),
            page_order: VecDeque::new(),
            loading: HashSet::new(),
            page_errors: HashMap::new(),
            current: None,
            active: None,
            tool: Tool::Select,
            mode: Mode::Line,
            depth_text: String::new(),
            view: View::default(),
            trace_whole_style: false,
            measure: Vec::new(),
            calibrate: Vec::new(),
            dialog: None,
            selected: None,
            status: String::new(),
            moving: None,
            rename: None,
            dark: false,
            keys: keys::Keys::default(),
            bars: bars::Bars::default(),
            bar_move: bars::Moving::default(),
            settings_open: false,
            choosing: None,
            keys_note: String::new(),
            scale_text: String::new(),
            scale_text_for: None,
            allow_close: false,
            tx,
            rx,
            counting: HashMap::new(),
            epoch: 0,
            revision: 0,
            totals: None,
            title_shown: None,
            stale: HashSet::new(),
            waiting: VecDeque::new(),
            generation: 0,
            finding: None,
            naming: None,
            overlapping: None,
            tagging: None,
            region: RegionDraw::Zone,
            selected_region: None,
            diffs: HashMap::new(),
            diffing: HashSet::new(),
            diff_failed: HashSet::new(),
            tweaking: false,
            show_changes: true,
            list: ListView::default(),
            ai: ai::Assistant::new(),
            ctx: None,
            platform: Platform::desktop(),
            browser: None,
            touch: touch::Touch::default(),
            sticky_square: false,
            sticky_no_snap: false,
            show_sheets: true,
            show_list: true,
            unsaved_since: None,
            in_front: true,
            settings: None,
            narrow: false,
            system: None,
            picking: None,
            share_open: false,
            share_from: egui::Rect::NOTHING,
            scale_open: false,
            text_size: TextSize::default(),
            tool_before: None,
            offer: None,
            palette: None,
            in_cloud: false,
            cloud_there: false,
            home: None,
            compact: false,
        }
    }

    /// Give background work a way to wake the window.
    /// Remember the settings in a file of the app's own, and take up what it holds: for
    /// where the window's usual store has nowhere to keep them.
    pub fn keep_settings_in(&mut self, path: PathBuf) {
        let file = SettingsFile::open(path);
        self.restore(Some(&file));
        self.settings = Some(file);
    }

    /// Take up what was remembered from the last run: the dark sheet and the keys.
    pub fn restore(&mut self, storage: Option<&dyn eframe::Storage>) {
        let Some(storage) = storage else {
            return;
        };
        self.set_dark(storage.get_string(DARK_KEY).as_deref() == Some("true"));
        if let Some(keys) = storage.get_string(KEYS_KEY) {
            self.keys = keys::Keys::from_text(&keys);
        }
        if let Some(mode) = storage.get_string(PENCIL_KEY) {
            self.touch.mode = touch::PencilMode::from_text(&mode);
        }
        if let Some(bars) = storage.get_string(BARS_KEY) {
            self.bars = bars::Bars::from_text(&bars);
        }
        if let Some(size) = storage.get_string(TEXT_KEY) {
            self.set_text_size(TextSize::from_text(&size));
        }
        self.in_cloud = storage.get_string(CLOUD_KEY).as_deref() == Some("true");
    }

    /// Make the words larger or smaller (a screen that is touched).
    pub fn set_text_size(&mut self, size: TextSize) {
        self.text_size = size;
        if let Some(ctx) = self.ctx.clone() {
            self.style(&ctx);
        }
    }

    pub fn set_context(&mut self, ctx: &egui::Context) {
        self.ctx = Some(ctx.clone());
        if self.platform.touch {
            theme::install_touch(ctx);
        } else {
            theme::install(ctx);
        }
        self.style(ctx);
    }

    /// How things are sized: for a pointer, or for a fingertip.
    fn style(&self, ctx: &egui::Context) {
        // Small text carries the caveats (what a dialog does, the privacy note, a sheet's
        // scale), so it is kept readable rather than egui's 9 point default.
        let touch = self.platform.touch;
        let body = self.text_size.points();
        ctx.all_styles_mut(|s| {
            s.text_styles
                .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
            if touch {
                // Sized for a fingertip: larger text, and buttons with room around them and
                // 44 points high, the least a finger presses surely.
                for (style, size) in [
                    (egui::TextStyle::Small, (body - 3.5).max(12.5)),
                    (egui::TextStyle::Body, body),
                    (egui::TextStyle::Button, body),
                    (egui::TextStyle::Monospace, body - 1.0),
                    (egui::TextStyle::Heading, body + 5.0),
                ] {
                    s.text_styles
                        .insert(style, egui::FontId::proportional(size));
                }
                s.spacing.button_padding = egui::vec2(11.0, 7.0);
                s.spacing.item_spacing = egui::vec2(8.0, 7.0);
                s.spacing.interact_size = egui::vec2(44.0, 44.0);
                s.spacing.icon_width = 22.0;
                s.spacing.icon_width_inner = 12.0;
                s.spacing.scroll.bar_width = 12.0;
                s.spacing.menu_margin = egui::Margin::same(8);
            }
        });
    }

    fn say(&mut self, text: impl Into<String>) {
        self.status = text.into();
    }

    // ---- editing with undo ----

    /// Run an edit of the job. On success the previous state goes on the undo stack; on failure
    /// nothing changes and the reason is shown.
    fn edit<T>(&mut self, f: impl FnOnce(&mut Job) -> takeoff::Result<T>) -> Option<T> {
        let before = self.job.clone();
        match f(&mut self.job) {
            Ok(v) => {
                if self.job != before {
                    self.record(before);
                }
                Some(v)
            }
            Err(e) => {
                self.job = before;
                self.say(e.to_string());
                None
            }
        }
    }

    /// Put the state before a change on the undo stack.
    fn record(&mut self, before: Job) {
        self.undo.push(Step {
            job: before,
            counting: self.counting.keys().copied().collect(),
        });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
        self.epoch += 1;
        self.revision += 1;
    }

    /// Say that `job` was changed directly, not through an edit, so that quantities are worked
    /// out again. Undo, opening a takeoff and the panels' own edits do this themselves.
    pub fn job_changed(&mut self) {
        self.revision += 1;
    }

    /// The job's quantities, worked out again only when the job has changed.
    pub fn summary(&mut self) -> Arc<Summary> {
        self.totals().summary.clone()
    }

    /// The job's quantities with their rows looked up by item and sheet.
    pub(crate) fn totals(&mut self) -> Arc<Totals> {
        match &self.totals {
            Some((revision, totals)) if *revision == self.revision => totals.clone(),
            _ => {
                let totals = Arc::new(Totals::new(self.job.summary()));
                self.totals = Some((self.revision, totals.clone()));
                totals
            }
        }
    }

    /// A number that changes whenever an edit is recorded or the job is replaced: see
    /// [`App::tweaked`].
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The panels changed the job directly (a dragged value, a typed name, a colour): make it
    /// undoable. `before` is the job before this frame's panels ran and `epoch` what
    /// [`App::epoch`] was then. A drag or a spell of typing (`held`) is one step, not one per
    /// frame.
    pub(crate) fn tweaked(&mut self, before: Option<Job>, epoch: u64, held: bool) {
        // An edit that went through `edit` is on the stack already, and a job that was opened
        // or restored is not a change to undo.
        if let Some(before) = before
            && self.epoch == epoch
            && self.job != before
        {
            if self.tweaking {
                self.dirty = true;
                self.revision += 1;
            } else {
                self.record(before);
            }
            self.tweaking = true;
        }
        if !held {
            self.tweaking = false;
        }
    }

    /// Show the sheet after (`1`) or before (`-1`) the current one.
    pub fn step_sheet(&mut self, by: isize) {
        let sheets = self.job.sheets.len();
        let Some(at) = self
            .current
            .and_then(|id| self.job.sheets.iter().position(|s| s.id == id))
        else {
            return;
        };
        let next = at.saturating_add_signed(by).min(sheets.saturating_sub(1));
        if next != at && self.may_switch() {
            let (id, name) = (self.job.sheets[next].id, self.job.sheets[next].name.clone());
            self.show_sheet(id);
            self.say(format!("{name} ({} of {sheets})", next + 1));
        }
    }

    /// Whether the tool, the item or the sheet may be changed now. Not while something is half
    /// drawn: its points would be thrown away. Says so if not.
    pub fn may_switch(&mut self) -> bool {
        if self.drawing() {
            self.say("Finish what you are drawing (Enter) or cancel it (Esc) first.");
            false
        } else {
            true
        }
    }

    /// Whether a run, a polygon or a calibration is half drawn, or a volume waits for its depth.
    pub fn drawing(&self) -> bool {
        // A volume waiting for its height or depth is added to the sheet on screen.
        !self.measure.is_empty()
            || !self.calibrate.is_empty()
            || matches!(self.dialog, Some(Dialog::Depth { .. }))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The job was put back to an earlier or later state. `recount` are the count items whose
    /// hits may be incomplete in it.
    fn after_history(&mut self, mut recount: Vec<u64>) {
        self.dirty = true;
        self.epoch += 1;
        self.revision += 1;
        self.selected = None;
        self.selected_region = None;
        self.rename = None;
        self.scale_text_for = None;
        // Searches in flight would write into the restored state; what they were counting is
        // counted afresh.
        recount.extend(self.counting.keys());
        self.counting.clear();
        self.stale.clear();
        self.finding = None;
        self.naming = None;
        self.overlapping = None;
        self.tagging = None;
        self.tweaking = false;
        self.diff_failed.clear();
        self.sync_pages();
        if self.current.is_some_and(|id| self.job.sheet(id).is_none()) {
            self.current = None;
        }
        if self.active.is_some_and(|id| self.job.item(id).is_none()) {
            self.active = None;
        }
        if self.current.is_none()
            && let Some(first) = self.job.sheets.first().map(|s| s.id)
        {
            self.show_sheet(first);
        }
        recount.sort_unstable();
        recount.dedup();
        self.start_counts(&recount, None);
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(Step {
                job: std::mem::replace(&mut self.job, prev.job),
                counting: self.counting.keys().copied().collect(),
            });
            self.after_history(prev.counting);
            self.say("Undone");
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(Step {
                job: std::mem::replace(&mut self.job, next.job),
                counting: self.counting.keys().copied().collect(),
            });
            self.after_history(next.counting);
            self.say("Redone");
        }
    }

    // ---- drawings ----

    fn doc(&mut self, file: &Path) -> Result<&Doc, String> {
        if !self.docs.contains_key(file) {
            let bytes = Arc::new(takeoff::read(file).map_err(|e| e.to_string())?);
            let pool = RenderPool::new(bytes.clone(), 2, RenderConfig::default());
            self.docs.insert(
                file.to_path_buf(),
                Doc {
                    pool,
                    bytes,
                    lanes: Vec::new(),
                    lens: None,
                },
            );
        }
        self.docs
            .get(file)
            .ok_or_else(|| "the drawing is not open".to_string())
    }

    /// Let go of the drawings no sheet uses any more: each holds the whole file and its own
    /// render threads. One a sheet needs again, after an undo, is opened again when shown.
    pub(crate) fn close_unused_docs(&mut self) {
        let used: HashSet<&Path> = self
            .job
            .sheets
            .iter()
            .flat_map(|s| {
                std::iter::once(s.file.as_path())
                    .chain(s.previous.as_ref().map(|p| p.file.as_path()))
            })
            .collect();
        self.docs.retain(|file, _| used.contains(file.as_path()));
    }

    /// Add every page of the given PDFs to the job as sheets.
    pub fn add_files(&mut self, files: &[PathBuf]) {
        let mut found: Vec<(PathBuf, usize)> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for file in files {
            let file = std::path::absolute(file).unwrap_or_else(|_| file.clone());
            let pages = self.doc(&file).and_then(|d| {
                Document::open(d.bytes.clone())
                    .map(|doc| takeoff::page_count(&doc))
                    .map_err(|e| e.to_string())
            });
            match pages {
                Ok(0) => problems.push(format!("{}: no pages", file.display())),
                Ok(n) => found.push((file, n)),
                Err(e) => problems.push(format!("{}: {e}", file.display())),
            }
        }
        let known: HashSet<u64> = self.job.sheets.iter().map(|s| s.id).collect();
        self.edit(|job| {
            for (file, pages) in &found {
                for page in 0..*pages {
                    job.add_sheet(file, page, &sheet_name(file, page, *pages));
                }
            }
            Ok(())
        });
        let new: Vec<u64> = self
            .job
            .sheets
            .iter()
            .map(|s| s.id)
            .filter(|id| !known.contains(id))
            .collect();
        // The symbols and text already being counted are looked for on the new sheets too.
        let counts = self.searchable();
        if !new.is_empty() && !counts.is_empty() {
            self.start_counts(&counts, Some(&new));
        }
        if let Some(p) = problems.first() {
            self.say(format!("Couldn't open {p}"));
        } else if !new.is_empty() && !counts.is_empty() {
            self.say(format!(
                "Added {}. Counting your {} on them…",
                count(new.len(), "sheet"),
                count(counts.len(), "count item")
            ));
        } else {
            self.say(format!("Added {}", count(new.len(), "sheet")));
        }
        if self.current.is_none()
            && let Some(first) = self.job.sheets.first().map(|s| s.id)
        {
            self.show_sheet(first);
        }
    }

    pub fn show_sheet(&mut self, id: u64) {
        if self.job.sheet(id).is_none() {
            return;
        }
        self.current = Some(id);
        self.view.reset();
        self.measure.clear();
        self.calibrate.clear();
        self.selected = None;
        self.selected_region = None;
        self.load_page(id);
    }

    /// Forget pages and comparisons read from a drawing their sheet no longer shows (after a
    /// revision, or undoing one).
    fn sync_pages(&mut self) {
        let job = &self.job;
        let source = |id: &u64| job.sheet(*id).map(|s| (s.file.clone(), s.page));
        let before = self.pages.len();
        self.pages
            .retain(|id, l| source(id).is_some_and(|s| s == l.source));
        self.page_order.retain(|id| self.pages.contains_key(id));
        self.diffs.retain(|id, (key, _)| {
            job.sheet(*id).is_some_and(|s| {
                s.previous.as_ref().is_some_and(|p| {
                    key.0 == (s.file.clone(), s.page) && key.1 == (p.file.clone(), p.page)
                })
            })
        });
        if self.pages.len() != before {
            self.view.redraw();
        }
    }

    /// The current sheet's page, once it has been read.
    pub fn page(&self) -> Option<&Loaded> {
        self.pages.get(&self.current?)
    }

    fn load_page(&mut self, sheet: u64) {
        if self.pages.contains_key(&sheet) || self.loading.contains(&sheet) {
            return;
        }
        let Some((file, index)) = self.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) else {
            return;
        };
        let bytes = match self.doc(&file) {
            Ok(d) => d.bytes.clone(),
            Err(e) => {
                self.page_errors.insert(sheet, e);
                return;
            }
        };
        self.page_errors.remove(&sheet);
        self.loading.insert(sheet);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let unit = self.job.unit;
        let source = (file, index);
        std::thread::spawn(move || {
            let result = Document::open(bytes)
                .map_err(takeoff::TakeoffError::from)
                .and_then(|doc| takeoff::extract_page(&doc, index))
                .map(|page| Loaded {
                    snapper: Arc::new(Snapper::new(&page)),
                    runs: Arc::default(),
                    scales: takeoff::text::scale_notes(&page, unit),
                    page: Arc::new(page),
                    source: source.clone(),
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Page {
                sheet,
                source,
                result,
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Take in finished background work. Called every frame.
    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Diff { sheet, key, result } => {
                    self.diffing.remove(&sheet);
                    match result {
                        Ok(diff) => {
                            let touched = takeoff::revise::affected(&self.job, sheet, &diff);
                            if self.current == Some(sheet) {
                                self.say(if diff.is_empty() {
                                    "The revision's linework and text are the same as before.".to_string()
                                } else {
                                    format!(
                                        "{} changed in this revision (green added, red removed). {touched} of your marks and measurements are in them: check those.",
                                        count(diff.boxes.len(), "place")
                                    )
                                });
                            }
                            self.diffs.insert(sheet, (key, Arc::new(diff)));
                            self.sync_pages();
                        }
                        Err(e) => {
                            self.diff_failed.insert(sheet);
                            self.say(format!("Couldn't compare with the earlier drawing: {e}"));
                        }
                    }
                }
                Msg::Names {
                    generation,
                    skipped,
                    result,
                } => {
                    if self.naming != Some(generation) {
                        continue;
                    }
                    self.naming = None;
                    let unread = if skipped > 0 {
                        format!(
                            " {} could not be read and {} left out.",
                            count(skipped, "sheet"),
                            if skipped == 1 { "was" } else { "were" }
                        )
                    } else {
                        String::new()
                    };
                    match result {
                        Ok(list) if list.is_empty() && skipped > 0 => {
                            self.say(format!("No sheet numbers could be read.{unread}"))
                        }
                        Ok(list) if !list.is_empty() && skipped > 0 => {
                            self.say(unread.trim().to_string());
                            self.offer(Dialog::Names { list });
                        }
                        Ok(list) if list.is_empty() => self.say(
                            "No sheet numbers could be read from the title blocks. Rename sheets by double-clicking them.",
                        ),
                        Ok(list) => {
                            self.status.clear();
                            self.offer(Dialog::Names { list });
                        }
                        Err(e) => self.say(format!("Couldn't read the sheets: {e}")),
                    }
                }
                Msg::Tags {
                    generation,
                    skipped,
                    found,
                } => {
                    if self.tagging != Some(generation) {
                        continue;
                    }
                    self.tagging = None;
                    let unread = if skipped > 0 {
                        format!(
                            " {} could not be read and {} NOT searched.",
                            count(skipped, "sheet"),
                            if skipped == 1 { "was" } else { "were" }
                        )
                    } else {
                        String::new()
                    };
                    // What is already counted as text need not be offered again.
                    let counted: Vec<String> = self
                        .job
                        .items
                        .iter()
                        .filter_map(|i| i.count()?.text.as_ref())
                        .map(|q| q.text.to_uppercase())
                        .collect();
                    let list: Vec<TagOffer> = found
                        .into_iter()
                        .filter(|t| !counted.contains(&t.text.to_uppercase()))
                        .map(|t| TagOffer {
                            count: t.count(),
                            sheets: t.pages(),
                            // A tag with its second line (`P1 / 4`) splits the count of the
                            // tag itself: offered, and left for the user to tick.
                            add: !t.text.contains(takeoff::text::STACK),
                            text: t.text,
                        })
                        .collect();
                    if list.is_empty() {
                        self.say(format!(
                            "No tags found that are not counted already. Use Count text to count one by name.{unread}"
                        ));
                    } else {
                        self.say(format!(
                            "{} found. Choose which to count.{unread}",
                            count(list.len(), "tag")
                        ));
                        self.offer(Dialog::Tags { list });
                    }
                }
                Msg::Overlaps {
                    generation,
                    skipped,
                    gridless,
                    found,
                } => {
                    if self.overlapping != Some(generation) {
                        continue;
                    }
                    self.overlapping = None;
                    let mut notes = Vec::new();
                    if gridless > 0 {
                        notes.push(format!(
                            "{} {} no column lines that could be read",
                            count(gridless, "sheet"),
                            if gridless == 1 { "has" } else { "have" }
                        ));
                    }
                    if skipped > 0 {
                        notes.push(format!("{} could not be read", count(skipped, "sheet")));
                    }
                    let notes = if notes.is_empty() {
                        String::new()
                    } else {
                        format!(" {}.", notes.join("; "))
                    };
                    // What is already left out need not be offered again.
                    let list: Vec<OverlapOffer> = found
                        .into_iter()
                        .filter(|d| self.job.sheet(d.sheet).is_some())
                        .filter(|d| !self.left_out(d.sheet, d.rect))
                        .map(|found| OverlapOffer {
                            apply: !found.overlap.whole,
                            found,
                        })
                        .collect();
                    if list.is_empty() {
                        self.say(format!(
                            "No two sheets share column lines that are not already left out.{notes}"
                        ));
                    } else {
                        self.say(format!(
                            "{} of sheets {} also drawn on an earlier sheet.{notes}",
                            count(list.len(), "part"),
                            if list.len() == 1 { "is" } else { "are" }
                        ));
                        self.offer(Dialog::Overlaps { list });
                    }
                }
                Msg::Page {
                    sheet,
                    source,
                    result,
                } => {
                    self.loading.remove(&sheet);
                    // The sheet was given another drawing while this one was being read.
                    if self.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) != Some(source) {
                        continue;
                    }
                    match result {
                        Ok(loaded) => {
                            self.pages.insert(sheet, loaded);
                            self.page_order.retain(|s| *s != sheet);
                            self.page_order.push_back(sheet);
                            while self.page_order.len() > PAGE_CACHE {
                                match self.page_order.pop_front() {
                                    // The sheet on screen stays, and stays in the queue.
                                    Some(old) if Some(old) == self.current => {
                                        self.page_order.push_back(old);
                                    }
                                    Some(old) => {
                                        self.pages.remove(&old);
                                    }
                                    None => break,
                                }
                            }
                        }
                        Err(e) => {
                            self.page_errors.insert(sheet, e);
                        }
                    }
                }
                Msg::Found {
                    generation,
                    skipped,
                    left_out,
                    result,
                } => {
                    if self.finding != Some(generation) {
                        continue;
                    }
                    self.finding = None;
                    // Said after what was found, when some sheets were not looked at.
                    let large = if left_out.is_empty() {
                        String::new()
                    } else {
                        let (was, them) = if left_out.len() == 1 {
                            ("was", "it")
                        } else {
                            ("were", "them")
                        };
                        format!(
                            " {} {was} too large to search together with the rest: symbols you add are still counted on {them}.",
                            count(left_out.len(), "sheet"),
                        )
                    };
                    match result {
                        Ok(list) if skipped > 0 => {
                            self.say(format!(
                                "{} found, but {} could not be read and {} NOT searched: nothing on them is in these counts.{large}",
                                count(list.len(), "repeated symbol"),
                                count(skipped, "sheet"),
                                if skipped == 1 { "was" } else { "were" }
                            ));
                            if !list.is_empty() {
                                self.offer(Dialog::Found { list, left_out });
                            }
                        }
                        Ok(list) if list.is_empty() => self.say(format!(
                            "No repeated symbols found. Pick one yourself with Pick symbol.{large}"
                        )),
                        Ok(list) => {
                            self.say(format!(
                                "{} found. Choose which to count.{large}",
                                count(list.len(), "repeated symbol")
                            ));
                            self.offer(Dialog::Found { list, left_out });
                        }
                        Err(e) => self.say(format!("Couldn't search the sheets: {e}")),
                    }
                }
                Msg::Ai(then) => then(self),
                Msg::Hits {
                    item,
                    sheet,
                    generation,
                    result,
                } => {
                    let Some(count) = self.counting.get_mut(&item) else {
                        continue;
                    };
                    if count.generation != generation {
                        continue;
                    }
                    count.left = count.left.saturating_sub(1);
                    match result {
                        // Not an undo step of its own: it completes the edit that started it.
                        Ok(hits) => {
                            if self.job.merge_hits(item, sheet, &hits).is_ok() {
                                self.dirty = true;
                                self.revision += 1;
                            }
                        }
                        Err(_) => count.failed += 1,
                    }
                    if count.left == 0 {
                        let failed = count.failed;
                        self.counting.remove(&item);
                        let total = self.totals().count_total(item);
                        let name = self
                            .job
                            .item(item)
                            .map_or(String::new(), |i| i.name.clone());
                        self.say(if failed > 0 {
                            format!(
                                "{name}: {total} counted, but {} could not be searched and {} NOT in that count. Check the drawings are where the takeoff expects them, then Count again.",
                                crate::count(failed, "sheet"),
                                if failed == 1 { "is" } else { "are" }
                            )
                        } else {
                            format!(
                                "{name}: {total} found on {}. Use Add / remove to correct the count.",
                                crate::count(self.job.sheets.len(), "sheet")
                            )
                        });
                    }
                }
            }
        }
        ai::poll(self);
        // A result that wants a dialog waits for the one on screen.
        if self.dialog.is_none()
            && let Some(next) = self.waiting.pop_front()
        {
            self.dialog = Some(next);
        }
    }

    /// Show a dialog, after the one on screen if there is one: a background result must not
    /// throw away what is being typed.
    fn offer(&mut self, dialog: Dialog) {
        if self.dialog.is_some() {
            self.waiting.push_back(dialog);
        } else {
            self.dialog = Some(dialog);
        }
    }

    /// Whether background work is still running (pages loading or symbols being counted).
    pub fn busy(&self) -> bool {
        !self.loading.is_empty()
            || !self.counting.is_empty()
            || self.finding.is_some()
            || self.naming.is_some()
            || self.overlapping.is_some()
            || self.tagging.is_some()
            || !self.diffing.is_empty()
    }

    pub fn counting(&self, item: u64) -> bool {
        self.counting.contains_key(&item)
    }

    // ---- items ----

    fn numbered(&self, prefix: &str) -> String {
        let mut n = 1;
        loop {
            let name = format!("{prefix} {n}");
            if self.job.items.iter().all(|i| i.name != name) {
                return name;
            }
            n += 1;
        }
    }

    /// Add an empty item of a kind and make it the active one.
    pub fn new_item(&mut self, kind: Kind) -> Option<u64> {
        let name = self.numbered(match kind {
            Kind::Count => "Count",
            Kind::Length => "Length",
            Kind::Area => "Area",
            Kind::Volume => "Volume",
        });
        let id = self.edit(|job| {
            Ok(match kind {
                Kind::Count => job.add_count(&name),
                Kind::Length => job.add_length(&name),
                Kind::Area => job.add_area(&name),
                Kind::Volume => job.add_volume(&name),
            })
        });
        self.active = id.or(self.active);
        id
    }

    pub fn new_count(&mut self) -> Option<u64> {
        self.new_item(Kind::Count)
    }

    pub fn new_length(&mut self) -> Option<u64> {
        self.new_item(Kind::Length)
    }

    /// The active item if it is of the wanted kind; otherwise a new one.
    fn active_of(&mut self, kind: Kind) -> Option<u64> {
        match self.active {
            Some(id) if self.job.item(id).is_some_and(|i| i.what() == kind) => {
                // Working on a hidden item shows it again: its marks must be seen to be edited.
                self.set_hidden(id, false);
                Some(id)
            }
            _ => self.new_item(kind),
        }
    }

    /// The Measure mode that adds to an item of `kind`, keeping the shape in use.
    pub fn mode_for(&self, kind: Kind) -> Option<Mode> {
        let shape = self.mode.shape().unwrap_or(ShapeKind::Rectangle);
        match kind {
            Kind::Count => None,
            Kind::Length => Some(Mode::Line),
            Kind::Area => Some(Mode::Area(shape)),
            Kind::Volume => Some(Mode::Volume(shape)),
        }
    }

    /// Choose what Measure draws, and switch to it.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.set_tool(Tool::Measure);
    }

    // ---- names ----

    /// Start typing a new name for an item or a sheet, in its list row.
    pub fn start_rename(&mut self, what: Named) {
        let text = match what {
            Named::Item(id) => self.job.item(id).map(|i| i.name.clone()),
            Named::Sheet(id) => self.job.sheet(id).map(|s| s.name.clone()),
        };
        self.rename = text.map(|text| Rename {
            what,
            text,
            focus: true,
        });
    }

    /// Apply the name being typed. An empty name leaves the old one.
    pub fn commit_rename(&mut self) {
        let Some(r) = self.rename.take() else {
            return;
        };
        if r.text.trim().is_empty() {
            return;
        }
        self.edit(|job| match r.what {
            Named::Item(id) => job.rename_item(id, &r.text),
            Named::Sheet(id) => job.rename_sheet(id, &r.text),
        });
    }

    /// Name one measurement, a run or a shape ("Feeder to MCC-1"); an empty name clears it.
    pub fn name_run(&mut self, item: u64, run: u64, name: &str) {
        self.edit(|job| job.name_measurement(item, run, name));
    }

    /// Show sheets light-on-dark, or as drawn.
    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            self.view.redraw();
        }
    }

    pub fn remove_item(&mut self, id: u64) {
        let name = self.job.item(id).map(|i| i.name.clone());
        let removed = self.edit(|job| {
            job.remove_item(id);
            Ok(())
        });
        if let (Some(()), Some(name)) = (removed, name) {
            self.say(format!("Deleted {name}. {}", self.keys.undo_hint()));
        }
        self.counting.remove(&id);
        if self.active == Some(id) {
            self.active = None;
        }
        self.selected = None;
    }

    /// Choosing a tool also picks an item it can work on, if the active one can't.
    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.moving = None;
        self.measure.clear();
        self.calibrate.clear();
        let want = match tool {
            Tool::Symbol | Tool::Count => Some(Kind::Count),
            // A cut-out goes into whatever area it is drawn in.
            Tool::Measure if matches!(self.mode, Mode::Cutout(_)) => None,
            Tool::Measure => Some(self.mode.kind()),
            Tool::Trace => Some(Kind::Length),
            _ => None,
        };
        if let Some(kind) = want
            && !self
                .active
                .and_then(|id| self.job.item(id))
                .is_some_and(|i| i.what() == kind)
        {
            self.active = self
                .job
                .items
                .iter()
                .find(|i| i.what() == kind)
                .map(|i| i.id);
        }
        let mut hint = String::from(match tool {
            Tool::Measure => self.mode.hint(),
            Tool::Region => self.region.hint(),
            _ => tool.hint(),
        });
        if self.platform.touch {
            // What is said of a mouse and keys is said of fingers instead.
            match (tool, self.mode) {
                (Tool::Select, _) => {
                    hint = "Drag to move the sheet, pinch to zoom. Tap a measurement to select it."
                        .into();
                }
                (Tool::Measure, Mode::Line) => {
                    hint = "Tap along the run; tap the last point again or choose Finish to end \
                            it. Rest a touch on the sheet to magnify, slide to aim, lift to place."
                        .into();
                }
                _ => {}
            }
        } else if tool == Tool::Measure {
            hint += &self.keys.measuring_hint();
        }
        self.say(hint);
    }

    // ---- counting ----

    /// Make the linework inside `rect` on the current sheet the active count item's symbol and
    /// count it on every sheet.
    pub fn pick_symbol(&mut self, rect: Rect) {
        let (Some(sheet), Some(loaded)) = (self.current, self.page().cloned()) else {
            return;
        };
        // A new symbol is a new item unless the active count item looks for nothing yet.
        let reuse = self.active.filter(|id| {
            self.job
                .item(*id)
                .and_then(|i| i.count())
                .is_some_and(|c| c.symbol.is_none() && c.text.is_none())
        });
        let name = match reuse.and_then(|id| self.job.item(id)) {
            Some(i) => i.name.clone(),
            None => self.numbered("Count"),
        };
        let template = match template_from_region(&loaded.page, rect, &name, false) {
            Ok(t) => t,
            Err(e) => {
                self.say(e.to_string());
                return;
            }
        };
        let symbol = Symbol {
            sheet,
            rect,
            template,
            tolerance: TOLERANCE,
            min_score: MIN_SCORE,
            rotation: Rotation::Any,
            mirror: false,
            strokes_only: false,
            max_clutter: None,
        };
        let item = self.edit(|job| {
            let item = reuse.unwrap_or_else(|| job.add_count(&name));
            job.set_symbol(item, symbol)?;
            Ok(item)
        });
        if let Some(item) = item {
            self.active = Some(item);
            self.start_count(item);
            if reuse.is_none() {
                // A new item: its name is the next thing to type.
                self.start_rename(Named::Item(item));
            }
        }
    }

    /// The count items that look for something: a symbol or text.
    fn searchable(&self) -> Vec<u64> {
        self.job
            .items
            .iter()
            .filter(|i| {
                i.count()
                    .is_some_and(|c| c.symbol.is_some() || c.text.is_some())
            })
            .map(|i| i.id)
            .collect()
    }

    /// Search every sheet for a count item's symbol or text, in the background.
    pub fn start_count(&mut self, item: u64) {
        if !self.searchable().contains(&item) {
            self.say("Pick a symbol first: choose Pick symbol and drag a box around one.");
            return;
        }
        self.start_counts(&[item], None);
        self.say("Counting…");
    }

    /// Search sheets (all of them, or only `sheets`) for several count items at once. Each
    /// sheet is read once and searched for every item, on a few threads however many items
    /// there are.
    fn start_counts(&mut self, items: &[u64], sheets: Option<&[u64]>) {
        let searches: Vec<(u64, Search)> = items
            .iter()
            .filter_map(|id| {
                let c = self.job.item(*id)?.count()?;
                match (&c.symbol, &c.text) {
                    (Some(symbol), _) => Some((*id, Search::Symbol(symbol.clone()))),
                    (None, Some(text)) => Some((*id, Search::Text(text.clone()))),
                    _ => None,
                }
            })
            .collect();
        // A count already running for one of the items covers other sheets: do them all.
        let partial = sheets.filter(|_| !searches.iter().any(|s| self.counting.contains_key(&s.0)));
        type Task = (u64, PathBuf, usize, Option<Arc<Page>>);
        let tasks: Vec<Task> = self
            .job
            .sheets
            .iter()
            .filter(|s| partial.is_none_or(|only| only.contains(&s.id)))
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.id, s.file.clone(), s.page, cached)
            })
            .collect();
        if searches.is_empty() || tasks.is_empty() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        for (item, _) in &searches {
            self.counting.insert(
                *item,
                Counting {
                    generation,
                    left: tasks.len(),
                    failed: 0,
                },
            );
        }
        let workers = tasks.len().min(4);
        let queue = Arc::new(Mutex::new(tasks));
        let searches = Arc::new(searches);
        for _ in 0..workers {
            let (queue, searches, tx, ctx) = (
                queue.clone(),
                searches.clone(),
                self.tx.clone(),
                self.ctx.clone(),
            );
            std::thread::spawn(move || {
                let mut open: HashMap<PathBuf, Document> = HashMap::new();
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop());
                    let Some((sheet, file, index, cached)) = next else {
                        break;
                    };
                    // Whatever goes wrong with a sheet, every item hears about it: a count
                    // that never finishes, or finishes short without saying so, is worse.
                    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let page = match cached {
                            Some(p) => p,
                            None => {
                                if !open.contains_key(&file) {
                                    open.insert(file.clone(), takeoff::open(&file)?);
                                }
                                let doc = open
                                    .get(&file)
                                    .ok_or(takeoff::TakeoffError::NoSuchPage(index))?;
                                Arc::new(takeoff::extract_page(doc, index)?)
                            }
                        };
                        // The page's index is built once for all the symbols searched for.
                        let mut indexes: [Option<PageIndex>; 2] = [None, None];
                        let hits: Vec<Vec<Hit>> = searches
                            .iter()
                            .map(|(_, search)| match search {
                                Search::Symbol(symbol) => {
                                    let index = indexes[usize::from(symbol.strokes_only)]
                                        .get_or_insert_with(|| {
                                            PageIndex::with_filter(&page, symbol.strokes_only)
                                        });
                                    find(index, &symbol.template, &symbol.options())
                                }
                                Search::Text(query) => takeoff::text::find_text(&page, query),
                            })
                            .collect();
                        Ok::<_, takeoff::TakeoffError>(hits)
                    }));
                    let found = match found {
                        Ok(Ok(hits)) => Ok(hits),
                        Ok(Err(e)) => Err(e.to_string()),
                        Err(_) => Err("the search stopped unexpectedly".to_string()),
                    };
                    for (i, (item, _)) in searches.iter().enumerate() {
                        let result = match &found {
                            Ok(hits) => Ok(hits.get(i).cloned().unwrap_or_default()),
                            Err(e) => Err(e.clone()),
                        };
                        let _ = tx.send(Msg::Hits {
                            item: *item,
                            sheet,
                            generation,
                            result,
                        });
                    }
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                }
            });
        }
    }

    /// Every sheet, as a task for a background search.
    fn sheet_tasks(&self) -> Vec<SheetTask> {
        self.job
            .sheets
            .iter()
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.id, s.file.clone(), s.page, cached)
            })
            .collect()
    }

    /// Whether the search for repeated symbols is running.
    pub fn finding(&self) -> bool {
        self.finding.is_some()
    }

    /// Look through every sheet for symbols that repeat, in the background. The user is then
    /// offered the list to choose from.
    pub fn find_symbols(&mut self) {
        if self.job.sheets.is_empty() {
            self.say("Add drawings first.");
            return;
        }
        if self.finding.is_some() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.finding = Some(generation);
        let tasks = self.sheet_tasks();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let (skipped, left_out, result) = search_symbols(tasks);
            let _ = tx.send(Msg::Found {
                generation,
                skipped,
                left_out,
                result,
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.say("Looking for repeated symbols…");
    }

    /// Add the ticked symbols of a finder result as count items, with their counts. One undo
    /// step. Returns how many were added. `left_out` are the sheets the search did not look
    /// at: the new items are counted on those afterwards.
    pub fn add_found(&mut self, list: Vec<FoundSymbol>, left_out: &[u64]) -> usize {
        self.add_found_named(list, &HashMap::new(), left_out).len()
    }

    /// [`App::add_found`], with names for some of the symbols (by `id`) in place of
    /// "Symbol 1". Returns the count items added, in the order of the list. `left_out` are the
    /// sheets the search did not look at: the new items are counted on those afterwards.
    pub(crate) fn add_found_named(
        &mut self,
        list: Vec<FoundSymbol>,
        names: &HashMap<usize, String>,
        left_out: &[u64],
    ) -> Vec<u64> {
        let picked: Vec<FoundSymbol> = list.into_iter().filter(|f| f.add).collect();
        if picked.is_empty() {
            return Vec::new();
        }
        let mut first = None;
        let wanted: HashSet<usize> = picked.iter().map(|f| f.id).collect();
        let added = self.edit(|job| {
            let mut n = 1;
            let mut items = Vec::new();
            for f in &picked {
                let given = names.get(&f.id).map(|n| n.trim()).filter(|n| !n.is_empty());
                let name = match given {
                    Some(name) => name.to_string(),
                    None => loop {
                        let name = format!("Symbol {n}");
                        n += 1;
                        if job.items.iter().all(|i| i.name != name) {
                            break name;
                        }
                    },
                };
                let item = job.add_count(&name);
                items.push(item);
                first.get_or_insert(item);
                let mut template = f.template.clone();
                template.name = name;
                job.set_symbol(
                    item,
                    Symbol {
                        sheet: f.sheet,
                        rect: f.rect,
                        template,
                        tolerance: TOLERANCE,
                        min_score: MIN_SCORE,
                        rotation: Rotation::Any,
                        mirror: false,
                        strokes_only: false,
                        max_clutter: None,
                    },
                )?;
                for (sheet, hits) in &f.hits {
                    if job.sheet(*sheet).is_none() {
                        continue;
                    }
                    // Copies that are part of a bigger symbol are found whenever this one is
                    // counted, so they are recorded too: taken out of the count if the bigger
                    // symbol is being added, where a re-count then leaves them out as well.
                    let part = f.inside.iter().filter(|i| i.0 == *sheet);
                    let mut all = hits.clone();
                    all.extend(part.clone().map(|i| i.1));
                    job.merge_hits(item, *sheet, &all)?;
                    for (_, hit, owner) in part {
                        if wanted.contains(owner) {
                            job.exclude_found(item, *sheet, hit.center);
                        }
                    }
                }
                // Copies only a variant of the symbol matched are kept as marks of their own.
                for (sheet, hits) in &f.extra {
                    if job.sheet(*sheet).is_none() {
                        continue;
                    }
                    for hit in hits {
                        job.add_found_mark(item, *sheet, hit)?;
                    }
                }
            }
            Ok(items)
        });
        let added = added.unwrap_or_default();
        if !added.is_empty() {
            self.active = first.or(self.active);
            self.say(format!(
                "Added {}. Rename them, and hide or delete the ones you don't need.",
                count(added.len(), "count item")
            ));
            // The search did not look at these sheets, so nothing on them is in the hits.
            let left_out: Vec<u64> = left_out
                .iter()
                .copied()
                .filter(|s| self.job.sheet(*s).is_some())
                .collect();
            if !left_out.is_empty() {
                self.start_counts(&added, Some(&left_out));
            }
        }
        added
    }

    /// Show or hide an item on the sheets. It stays in the quantities either way.
    pub fn set_hidden(&mut self, item: u64, hidden: bool) {
        if let Some(i) = self.job.item_mut(item)
            && i.hidden != hidden
        {
            i.hidden = hidden;
            self.dirty = true;
            self.revision += 1;
            if hidden && self.selected.is_some_and(|s| s.0 == item) {
                self.selected = None;
            }
        }
    }

    /// A click with the Add / remove tool.
    /// A tap with Add / remove. On the count of another item than the one being counted it
    /// asks which is meant (`pos` is where on the screen), since adding there is seldom it.
    pub fn tap_count(&mut self, at: Point, pos: egui::Pos2) {
        let Some(sheet) = self.current else {
            return;
        };
        let counted = |job: &Job, id: u64| {
            job.mark_at(id, sheet, at, job.mark_radius(id))
                .is_some_and(|m| !m.excluded)
        };
        let active = self
            .active
            .filter(|id| self.job.item(*id).is_some_and(|i| i.what() == Kind::Count));
        // The item's own count under the tap is taken off, as ever.
        let own = active.is_some_and(|id| counted(&self.job, id));
        let other = self
            .job
            .items
            .iter()
            .filter(|i| Some(i.id) != active && !i.hidden)
            .find(|i| counted(&self.job, i.id))
            .map(|i| (i.id, i.name.clone()));
        match (own, other, active) {
            (false, Some((item, _)), Some(_)) => {
                self.offer = Some(Offer {
                    item,
                    sheet,
                    at,
                    pos,
                });
            }
            // Nothing was being counted: what was tapped is.
            (false, Some((item, name)), None) => {
                self.active = Some(item);
                self.say(format!("{name}. Tap to add to its count or take away."));
            }
            _ => self.click_count(at),
        }
    }

    /// Make an item the one being worked on, with a tool in hand that suits it.
    pub fn activate(&mut self, id: u64) {
        if !self.may_switch() {
            return;
        }
        let Some(kind) = self.job.item(id).map(|i| i.what()) else {
            return;
        };
        self.active = Some(id);
        match (self.mode_for(kind), self.tool) {
            (None, Tool::Measure | Tool::Trace) => self.set_tool(Tool::Count),
            (Some(mode), Tool::Trace) if kind == Kind::Length => self.mode = mode,
            (Some(mode), Tool::Symbol | Tool::Count | Tool::Measure | Tool::Trace) => {
                self.set_mode(mode)
            }
            (Some(mode), _) => self.mode = mode,
            (None, _) => {}
        }
        // Choosing the tool may have chosen an item of its own.
        self.active = Some(id);
    }

    pub fn click_count(&mut self, at: Point) {
        let (Some(sheet), Some(item)) = (self.current, self.active_of(Kind::Count)) else {
            return;
        };
        if let Some(edit) = self.edit(|job| job.toggle_mark(item, sheet, at)) {
            self.say(match edit {
                MarkEdit::Added => "Added to the count. Drag it to move it.",
                MarkEdit::Removed => "Removed from the count",
                MarkEdit::Excluded => "Removed from the count (click there again to put it back)",
                MarkEdit::Restored => "Counted again",
            });
        }
    }

    /// Drop a dragged mark of the active count item at `to`.
    pub fn move_mark(&mut self, mark: u64, to: Point) {
        let Some(item) = self.active else {
            return;
        };
        if self.edit(|job| job.move_mark(item, mark, to)).is_some() {
            self.say("Moved");
        }
    }

    // ---- measuring ----

    /// Finish the measurement being drawn and add it to the active length item.
    pub fn finish_measure(&mut self) {
        if self.mode.polygon() {
            self.finish_polygon();
            return;
        }
        if self.mode != Mode::Line {
            return;
        }
        let mut points = std::mem::take(&mut self.measure);
        points.dedup_by(|a, b| takeoff_dist(*a, *b) < 0.05);
        if points.len() < 2 {
            return;
        }
        let (Some(sheet), Some(item)) = (self.current, self.active_of(Kind::Length)) else {
            return;
        };
        if self
            .edit(|job| job.add_run(item, sheet, vec![points], false))
            .is_some()
        {
            self.say_run_added(item, sheet);
        }
    }

    fn say_run_added(&mut self, item: u64, sheet: u64) {
        let name = self
            .job
            .item(item)
            .map_or(String::new(), |i| i.name.clone());
        let s = self.summary();
        let row = s
            .lengths
            .iter()
            .find(|r| r.item == item && r.sheet == sheet);
        let text = match row.and_then(|r| r.length) {
            Some(v) => format!("{name}: {} on this sheet", fmt_length(v, self.job.unit)),
            None => format!("{name}: added. Set this sheet's scale to get real lengths."),
        };
        self.say(text);
    }

    /// A click with the Trace tool: take the run under `at`.
    pub fn trace_at(&mut self, at: Point, radius: f64) {
        let (Some(sheet), Some(loaded)) = (self.current, self.page().cloned()) else {
            return;
        };
        let grid = loaded
            .runs
            .get_or_init(|| Arc::new(RunIndex::grid(&loaded.page)))
            .clone();
        let index = RunIndex::with_grid(&loaded.page, grid);
        let Some(seed) = index.pick(at, radius) else {
            let any = loaded
                .page
                .segments
                .iter()
                .any(|s| loaded.page.style(s).is_some_and(|st| st.stroked()));
            self.say(if any {
                "No line to trace there. Click right on a line; lines drawn as filled shapes can't be traced, so use Measure for those."
            } else {
                "Trace can't be used on this sheet: its lines are drawn as filled shapes, not as lines. Use Measure and click along the run."
            });
            return;
        };
        let ids = if self.trace_whole_style {
            index.same_style(seed)
        } else {
            index.trace(seed, &TraceOptions::default())
        };
        let paths = polylines(&lines(&loaded.page, ids));
        let Some(item) = self.active_of(Kind::Length) else {
            return;
        };
        // A second click on the same run (or a double-click) must not measure it twice.
        let already = self
            .job
            .item(item)
            .and_then(|i| i.length())
            .is_some_and(|l| {
                l.runs
                    .iter()
                    .any(|r| r.sheet == sheet && r.traced && r.paths == paths)
            });
        if already {
            self.say("That run is already measured. Select it and press Delete to take it out.");
            return;
        }
        if self
            .edit(|job| job.add_run(item, sheet, paths, true))
            .is_some()
        {
            self.say_run_added(item, sheet);
        }
    }

    /// The shape from `a` to `b` is drawn: add it as an area, or ask for a volume's height or
    /// depth first.
    pub fn finish_shape(&mut self, a: Point, b: Point) {
        let Some(shape) = self.mode.shape() else {
            return;
        };
        self.finish_outline(outline(shape, a, b));
    }

    /// The corners clicked so far are a polygon: add it.
    pub fn finish_polygon(&mut self) {
        let mut points = std::mem::take(&mut self.measure);
        points.dedup_by(|a, b| takeoff_dist(*a, *b) < 0.05);
        if points.len() >= 2 && takeoff_dist(points[0], points[points.len() - 1]) < 0.05 {
            points.pop();
        }
        if points.len() < 3 {
            self.measure = points;
            self.say(
                "An area needs at least three corners. Keep clicking, or press Esc to cancel.",
            );
            return;
        }
        self.finish_outline(Outline::Polygon { points });
    }

    /// An outline is drawn: add it as an area, cut it out of the area it is in, or ask for a
    /// volume's height or depth first.
    fn finish_outline(&mut self, outline: Outline) {
        if outline.area() < 1.0 {
            self.say("That shape is too small. Click points further apart.");
            return;
        }
        match self.mode {
            Mode::Volume(_) => {
                self.status.clear();
                self.dialog = Some(Dialog::Depth {
                    outline,
                    text: self.depth_text.clone(),
                });
            }
            Mode::Cutout(_) => self.cut_out(outline),
            _ => {
                self.add_shape(outline, None);
            }
        }
    }

    /// Take an opening out of the area or volume it was drawn in.
    fn cut_out(&mut self, hole: Outline) {
        let Some(sheet) = self.current else {
            return;
        };
        let Some((item, shape)) = self.job.shape_at(sheet, hole.center(), 0.0) else {
            self.say(
                "Draw the cut-out inside an area or volume: it is taken out of the one it is in.",
            );
            return;
        };
        if self.edit(|job| job.add_hole(item, shape, hole)).is_none() {
            return;
        }
        self.active = Some(item);
        let text = self.job.item(item).and_then(|i| {
            let s = i.shapes()?.iter().find(|s| s.id == shape)?;
            Some(format!(
                "{}: {} after the cut-out",
                i.name,
                self.fmt_shape(s)
            ))
        });
        if let Some(text) = text {
            self.say(text);
        }
    }

    // ---- zones and count regions ----

    /// A box was dragged with the Regions tool.
    pub fn draw_region(&mut self, rect: Rect) {
        let Some(sheet) = self.current else {
            return;
        };
        let kind = match self.region {
            RegionDraw::Zone => {
                self.status.clear();
                self.dialog = Some(Dialog::Zone {
                    target: ZoneTarget::Rect(rect),
                    text: String::new(),
                });
                return;
            }
            RegionDraw::Exclude => RegionKind::Exclude,
            RegionDraw::Only => RegionKind::Only,
        };
        let before = self.summary();
        if self.edit(|job| job.add_region(sheet, rect, kind)).is_some() {
            let total = |s: &takeoff::job::Summary| s.counts.iter().map(|r| r.total).sum::<usize>();
            let dropped = total(&before).saturating_sub(total(&self.summary()));
            self.say(format!(
                "Region added: {} on this sheet {} no longer counted. Select it and press Delete to remove it.",
                count(dropped, "found symbol"),
                if dropped == 1 { "is" } else { "are" }
            ));
        }
    }

    /// Name a zone: a box drawn on the current sheet, or a whole sheet (an empty name takes
    /// the sheet out of its zone).
    pub fn set_zone(&mut self, target: ZoneTarget, name: &str) -> bool {
        let done = match target {
            ZoneTarget::Sheet(sheet) => self.edit(|job| job.set_sheet_zone(sheet, name)).is_some(),
            ZoneTarget::Rect(rect) => {
                let Some(sheet) = self.current else {
                    return false;
                };
                let kind = RegionKind::Zone {
                    name: name.to_string(),
                };
                self.edit(|job| job.add_region(sheet, rect, kind)).is_some()
            }
        };
        if done {
            self.say("Zone set. Quantities by zone are in the item details and the CSV.");
        }
        done
    }

    /// Choose what the Regions tool draws, and switch to it.
    pub fn set_region(&mut self, region: RegionDraw) {
        self.region = region;
        self.set_tool(Tool::Region);
    }

    // ---- text ----

    /// Count a piece of text (a tag such as `LP-1`) on every sheet, as a new count item.
    pub fn count_text(&mut self, text: &str, whole_word: bool) -> bool {
        let name = text.trim().to_string();
        let query = TextQuery {
            text: name.clone(),
            whole_word,
        };
        let item = self.edit(|job| {
            let item = job.add_count(&name);
            job.set_text(item, query)?;
            Ok(item)
        });
        let Some(item) = item else {
            return false;
        };
        self.active = Some(item);
        self.start_count(item);
        true
    }

    /// Whether the sheets are being searched for tags.
    pub fn tagging(&self) -> bool {
        self.tagging.is_some()
    }

    /// Look through every sheet for text that reads as a tag (`LP-1`, `EF-3`), in the
    /// background. The user is then offered the list to choose from.
    pub fn find_tags(&mut self) {
        if self.job.sheets.is_empty() {
            self.say("Add drawings first.");
            return;
        }
        if self.tagging.is_some() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.tagging = Some(generation);
        type Task = (PathBuf, usize, Option<Arc<Page>>);
        let tasks: Vec<Task> = self
            .job
            .sheets
            .iter()
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.file.clone(), s.page, cached)
            })
            .collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut open: HashMap<PathBuf, Option<Document>> = HashMap::new();
            let mut pages: Vec<Arc<Page>> = Vec::new();
            let mut skipped = 0;
            for (file, index, cached) in tasks {
                let page = cached.or_else(|| {
                    let doc = open
                        .entry(file.clone())
                        .or_insert_with(|| takeoff::open(&file).ok());
                    let page = takeoff::extract_page(doc.as_ref()?, index).ok()?;
                    Some(Arc::new(text_only(page)))
                });
                match page {
                    Some(page) => pages.push(page),
                    None => skipped += 1,
                }
            }
            let refs: Vec<&Page> = pages.iter().map(AsRef::as_ref).collect();
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                takeoff::text::tags(&refs, TAG_LIMIT)
            }))
            .unwrap_or_default();
            let _ = tx.send(Msg::Tags {
                generation,
                skipped,
                found,
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.say("Looking for tags…");
    }

    /// Add the ticked tags as count items and count them on every sheet. One undo step.
    /// Returns how many were added.
    pub fn add_tags(&mut self, list: &[TagOffer]) -> usize {
        let picked: Vec<&TagOffer> = list.iter().filter(|t| t.add).collect();
        if picked.is_empty() {
            return 0;
        }
        let items = self.edit(|job| {
            let mut items = Vec::new();
            for t in &picked {
                let item = job.add_count(&t.text);
                job.set_text(
                    item,
                    TextQuery {
                        text: t.text.clone(),
                        whole_word: true,
                    },
                )?;
                items.push(item);
            }
            Ok(items)
        });
        let Some(items) = items else {
            return 0;
        };
        self.active = items.first().copied();
        self.start_counts(&items, None);
        self.say(format!("Counting {}…", count(items.len(), "tag")));
        items.len()
    }

    /// Whether sheet numbers are being read.
    pub fn naming(&self) -> bool {
        self.naming.is_some()
    }

    /// Read the sheet number from every sheet's title block, in the background, and offer
    /// them as sheet names.
    pub fn name_sheets(&mut self) {
        if self.job.sheets.is_empty() || self.naming.is_some() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.naming = Some(generation);
        type Task = (u64, String, PathBuf, usize, Option<Arc<Page>>);
        let tasks: Vec<Task> = self
            .job
            .sheets
            .iter()
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.id, s.name.clone(), s.file.clone(), s.page, cached)
            })
            .collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut open: HashMap<PathBuf, Option<Document>> = HashMap::new();
            let mut list = Vec::new();
            let mut skipped = 0;
            for (sheet, old, file, index, cached) in tasks {
                let page = cached.or_else(|| {
                    let doc = open
                        .entry(file.clone())
                        .or_insert_with(|| takeoff::open(&file).ok());
                    let page = takeoff::extract_page(doc.as_ref()?, index).ok()?;
                    Some(Arc::new(page))
                });
                let Some(page) = page else {
                    skipped += 1;
                    continue;
                };
                if let Some(new) = takeoff::text::sheet_number(&page).filter(|n| *n != old) {
                    list.push(SheetName {
                        sheet,
                        old,
                        new,
                        apply: true,
                    });
                }
            }
            let result: Result<Vec<SheetName>, String> = Ok(list);
            let _ = tx.send(Msg::Names {
                generation,
                skipped,
                result,
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.say("Reading the title blocks…");
    }

    /// Rename the ticked sheets to the numbers read from them. One undo step.
    pub fn apply_names(&mut self, list: &[SheetName]) {
        // A name edited to nothing leaves that sheet as it is.
        let wanted = |n: &&SheetName| n.apply && !n.new.trim().is_empty();
        let n = list.iter().filter(wanted).count();
        let done = self.edit(|job| {
            for name in list.iter().filter(wanted) {
                if job.sheet(name.sheet).is_some() {
                    job.rename_sheet(name.sheet, &name.new)?;
                }
            }
            Ok(())
        });
        if done.is_some() {
            self.say(format!("Renamed {}", count(n, "sheet")));
        }
    }

    // ---- parts drawn on two sheets ----

    /// Whether the sheets are being compared by their column lines.
    pub fn overlapping(&self) -> bool {
        self.overlapping.is_some()
    }

    /// Whether a "don't count here" region already covers a box on a sheet.
    fn left_out(&self, sheet: u64, rect: Rect) -> bool {
        self.job.regions.iter().any(|r| {
            r.sheet == sheet
                && r.kind == RegionKind::Exclude
                && r.rect[0] <= rect[0] + 0.5
                && r.rect[1] <= rect[1] + 0.5
                && r.rect[2] >= rect[2] - 0.5
                && r.rect[3] >= rect[3] - 0.5
        })
    }

    /// Read every sheet's column lines, in the background, and offer the parts that an earlier
    /// sheet also shows as "don't count here" regions.
    pub fn find_overlaps(&mut self) {
        if self.job.sheets.len() < 2 {
            self.say("Finding what is drawn twice needs at least two sheets.");
            return;
        }
        if self.overlapping.is_some() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.overlapping = Some(generation);
        type Task = (u64, String, PathBuf, usize, Option<Arc<Page>>);
        let tasks: Vec<Task> = self
            .job
            .sheets
            .iter()
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.id, s.zone.clone(), s.file.clone(), s.page, cached)
            })
            .collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut open: HashMap<PathBuf, Option<Document>> = HashMap::new();
            let mut grids: Vec<(u64, String, Vec<GridLine>)> = Vec::new();
            let (mut skipped, mut gridless) = (0, 0);
            for (sheet, zone, file, index, cached) in tasks {
                let page = cached.or_else(|| {
                    let doc = open
                        .entry(file.clone())
                        .or_insert_with(|| takeoff::open(&file).ok());
                    let page = takeoff::extract_page(doc.as_ref()?, index).ok()?;
                    Some(Arc::new(page))
                });
                let Some(page) = page else {
                    skipped += 1;
                    continue;
                };
                let lines = columns(&page);
                if lines.is_empty() {
                    gridless += 1;
                } else {
                    grids.push((sheet, zone, lines));
                }
            }
            let sheets: Vec<Gridded> = grids
                .iter()
                .map(|(sheet, zone, lines)| Gridded {
                    sheet: *sheet,
                    zone,
                    lines,
                })
                .collect();
            let _ = tx.send(Msg::Overlaps {
                generation,
                skipped,
                gridless,
                found: duplicates(&sheets),
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.say("Reading the column lines…");
    }

    /// Leave the ticked parts out of the count. One undo step.
    pub fn apply_overlaps(&mut self, list: &[OverlapOffer]) {
        let n = list.iter().filter(|o| o.apply).count();
        let before = self.summary();
        let done = self.edit(|job| {
            for o in list.iter().filter(|o| o.apply) {
                if job.sheet(o.found.sheet).is_some() {
                    job.add_region(o.found.sheet, o.found.rect, RegionKind::Exclude)?;
                }
            }
            Ok(())
        });
        if done.is_some() {
            let total =
                |s: &takeoff::job::Summary| -> usize { s.counts.iter().map(|c| c.total).sum() };
            let fewer = total(&before).saturating_sub(total(&self.summary()));
            self.say(format!(
                "{} left out of the count: {} fewer. Click a box and press Delete to count it again.",
                count(n, "part"),
                count(fewer, "counted symbol")
            ));
        }
    }

    // ---- revisions ----

    /// The number of pages of a PDF, for choosing which one a sheet becomes.
    pub fn pages_of(&mut self, file: &Path) -> Result<usize, String> {
        let bytes = self.doc(file)?.bytes.clone();
        Document::open(bytes)
            .map(|doc| takeoff::page_count(&doc))
            .map_err(|e| e.to_string())
    }

    /// A revised PDF was picked for a sheet: ask which of its pages the sheet becomes.
    pub fn ask_revision(&mut self, sheet: u64, file: PathBuf) {
        let file = std::path::absolute(&file).unwrap_or(file);
        match self.pages_of(&file) {
            Ok(0) => self.say(format!("{}: no pages", file.display())),
            Ok(pages) => {
                let same = self.job.sheet(sheet).map_or(0, |s| s.page);
                self.status.clear();
                self.dialog = Some(Dialog::Revise {
                    sheet,
                    file,
                    pages,
                    page: same.min(pages - 1) + 1,
                    all: false,
                });
            }
            Err(e) => self.say(format!("Couldn't open {}: {e}", file.display())),
        }
    }

    /// Show a revised drawing in place of a sheet's (`page` is zero-based), keeping everything
    /// taken off it, and count its symbols again. With `all`, every sheet from the same PDF
    /// gets the page of the revision with its own page number.
    pub fn revise(&mut self, sheet: u64, file: &Path, page: usize, all: bool) -> bool {
        let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let pages = match self.pages_of(&file) {
            Ok(n) => n,
            Err(e) => {
                self.say(format!("Couldn't open {}: {e}", file.display()));
                return false;
            }
        };
        let Some(old) = self.job.sheet(sheet).map(|s| s.file.clone()) else {
            return false;
        };
        let targets: Vec<(u64, usize)> = if all {
            self.job
                .sheets
                .iter()
                .filter(|s| s.file == old && s.page < pages)
                .map(|s| (s.id, s.page))
                .collect()
        } else {
            vec![(sheet, page)]
        };
        let done = self.edit(|job| {
            for (id, page) in &targets {
                job.revise_sheet(*id, &file, *page)?;
            }
            Ok(())
        });
        if done.is_none() {
            return false;
        }
        self.sync_pages();
        self.diff_failed.clear();
        self.show_changes = true;
        if let Some(current) = self.current {
            self.load_page(current);
        }
        // The marks found on the old drawing are looked for again on the new one. Marks
        // added and removed by hand stay as they are.
        let counts = self.searchable();
        self.start_counts(&counts, None);
        self.say(format!(
            "{} now {} the revision. Symbols are being counted again; your own marks and measurements are kept.",
            count(targets.len(), "sheet"),
            if targets.len() == 1 { "shows" } else { "show" }
        ));
        true
    }

    /// What changed on the current sheet since the drawing it replaced, once compared.
    pub fn changes(&self) -> Option<&Diff> {
        self.diffs.get(&self.current?).map(|d| d.1.as_ref())
    }

    /// Whether the current sheet replaced an earlier drawing.
    pub fn revised(&self) -> bool {
        self.current
            .and_then(|id| self.job.sheet(id))
            .is_some_and(|s| s.previous.is_some())
    }

    /// Compare the current sheet with the drawing it replaced, in the background.
    pub fn load_changes(&mut self) {
        let Some(sheet) = self.current.and_then(|id| self.job.sheet(id)) else {
            return;
        };
        let (id, Some(previous)) = (sheet.id, sheet.previous.clone()) else {
            return;
        };
        if self.diffs.contains_key(&id)
            || self.diffing.contains(&id)
            || self.diff_failed.contains(&id)
        {
            return;
        }
        let Some(new) = self.pages.get(&id).map(|l| l.page.clone()) else {
            return;
        };
        let key: DiffKey = (
            (sheet.file.clone(), sheet.page),
            (previous.file.clone(), previous.page),
        );
        self.diffing.insert(id);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = takeoff::open(&previous.file)
                .and_then(|doc| takeoff::extract_page(&doc, previous.page))
                .map(|old| takeoff::revise::diff(&old, &new, 0.5))
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Diff {
                sheet: id,
                key,
                result,
            });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Add a drawn shape to the active area item, or with a height or depth to the active
    /// volume item.
    pub fn add_shape(&mut self, outline: Outline, depth: Option<&str>) -> bool {
        if let Some(text) = depth
            && let Err(e) = self.job.parse_depth(text)
        {
            self.say(e.to_string());
            return false;
        }
        let kind = if depth.is_some() {
            Kind::Volume
        } else {
            Kind::Area
        };
        let (Some(sheet), Some(item)) = (self.current, self.active_of(kind)) else {
            return false;
        };
        let Some(id) = self.edit(|job| job.add_shape(item, sheet, outline, depth)) else {
            return false;
        };
        if let Some(text) = depth {
            self.depth_text = text.trim().to_string();
        }
        let found = self.job.item(item).and_then(|i| {
            let shape = i.shapes()?.iter().find(|s| s.id == id)?;
            Some(format!("{}: {}", i.name, self.fmt_shape(shape)))
        });
        if let Some(text) = found {
            self.say(text);
        }
        true
    }

    pub fn delete_selected(&mut self) {
        if let Some(region) = self.selected_region.take() {
            self.edit(|job| {
                job.remove_region(region);
                Ok(())
            });
            self.say(format!("Region removed. {}", self.keys.undo_hint()));
            return;
        }
        if let Some((item, run)) = self.selected.take() {
            self.edit(|job| {
                if !job.remove_run(item, run) {
                    job.remove_shape(item, run);
                }
                Ok(())
            });
            self.say(format!("Measurement removed. {}", self.keys.undo_hint()));
        }
    }

    // ---- scale ----

    fn scope_sheets(&self, scope: Scope) -> Vec<u64> {
        let Some(current) = self.current.and_then(|id| self.job.sheet(id)) else {
            return Vec::new();
        };
        self.job
            .sheets
            .iter()
            .filter(|s| match scope {
                Scope::Sheet => s.id == current.id,
                Scope::File => s.file == current.file,
                Scope::All => true,
            })
            .map(|s| s.id)
            .collect()
    }

    /// Set the scale from text such as `1/8in=1ft`.
    pub fn set_scale(&mut self, text: &str, scope: Scope) -> bool {
        let sheets = self.scope_sheets(scope);
        let ok = self.edit(|job| job.set_scale(&sheets, text)).is_some();
        if ok {
            self.scale_text_for = None;
            self.say(format!("Scale set on {}", count(sheets.len(), "sheet")));
        }
        ok
    }

    /// Set the scale from two picked points and their real distance.
    pub fn apply_calibration(&mut self, a: Point, b: Point, length: &str, scope: Scope) -> bool {
        let sheets = self.scope_sheets(scope);
        let ok = self
            .edit(|job| job.calibrate(&sheets, a, b, length))
            .is_some();
        if ok {
            self.scale_text_for = None;
            self.calibrate.clear();
            self.say(format!(
                "Scale calibrated on {}",
                count(sheets.len(), "sheet")
            ));
        }
        ok
    }

    /// A click with the Calibrate tool.
    pub fn click_calibrate(&mut self, at: Point) {
        self.calibrate.push(at);
        if let [a, b] = self.calibrate[..] {
            self.status.clear();
            self.dialog = Some(Dialog::Calibrate {
                a,
                b,
                text: String::new(),
                scope: Scope::Sheet,
            });
        }
    }

    /// The current sheet's calibration line, if its scale was set that way.
    pub fn calibration_line(&self) -> Option<(Point, Point, String)> {
        let scale = self.job.sheet(self.current?)?.scale.as_ref()?;
        match &scale.source {
            ScaleSource::Calibrated { a, b, length } => Some((*a, *b, length.clone())),
            ScaleSource::Typed { .. } => None,
        }
    }

    // ---- files ----

    /// Open a takeoff, asking first if the one on screen has unsaved changes.
    /// Where a file is, as it is told: where the app keeps its own folder, the way to it
    /// from there, which is how the Files app shows it; elsewhere, the whole path.
    fn place(&self, path: &Path) -> String {
        match &self.platform.folder {
            Some(folder) => path
                .strip_prefix(folder)
                .ok()
                .filter(|p| !p.as_os_str().is_empty())
                .or_else(|| path.file_name().map(Path::new))
                .unwrap_or(path)
                .display()
                .to_string(),
            None => path.display().to_string(),
        }
    }

    /// Take in files given to the window: dropped on it, or sent by another app. A takeoff
    /// is opened; drawings are added to the one that is open.
    pub fn take_in(&mut self, files: Vec<PathBuf>) {
        let (jobs, pdfs): (Vec<PathBuf>, Vec<PathBuf>) =
            files.into_iter().partition(|p| is_takeoff(p));
        if let Some(job) = jobs.first() {
            self.request_open(job);
        }
        if !pdfs.is_empty() {
            self.add_files(&pdfs);
        }
    }

    /// The pencil was tapped twice on its side: between the tool in hand and Select, as
    /// between a pen and its eraser.
    /// The pencil was squeezed: the tools are offered where it is held (`at`, where the
    /// system says), or put away if they were out.
    pub fn pencil_squeezed(&mut self, at: Option<egui::Pos2>) {
        self.palette = match self.palette {
            Some(_) => None,
            None => Some(at.unwrap_or(self.view.rect.center())),
        };
    }

    pub fn pencil_tapped(&mut self) {
        if !self.may_switch() {
            return;
        }
        if self.tool == Tool::Select {
            if let Some(tool) = self.tool_before.take() {
                self.set_tool(tool);
            }
        } else {
            let was = self.tool;
            self.set_tool(Tool::Select);
            self.tool_before = Some(was);
        }
    }

    pub fn request_open(&mut self, path: &Path) {
        if self.dirty && self.saves_itself() {
            // Nothing to ask: what is open is saved first, as it would have been anyway.
            if self.job.sheets.is_empty() || self.save_itself() {
                self.open_job(path);
            }
        } else if self.dirty {
            self.dialog = Some(Dialog::ConfirmOpen {
                path: path.to_path_buf(),
            });
        } else {
            self.open_job(path);
        }
    }

    pub fn open_job(&mut self, path: &Path) {
        match Job::load(path) {
            Ok(job) => {
                self.take_job(job, Some(path));
                self.say(format!("Opened {}", self.place(path)));
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// Make `job` the takeoff being worked on, from `path` or new.
    fn take_job(&mut self, job: Job, path: Option<&Path>) {
        // The list is filtered and grouped as it was when the takeoff was saved.
        self.list.restore(&job.list);
        self.job = job;
        // Where the app's folder is can change (an update moves it), and a takeoff
        // names the drawings that are not beside it by their whole path.
        if let (Some(folder), Some(path)) = (&self.platform.folder, path) {
            for sheet in &mut self.job.sheets {
                for file in std::iter::once(&mut sheet.file)
                    .chain(sheet.previous.as_mut().map(|p| &mut p.file))
                {
                    if let Some(found) = refind(folder, path.parent(), file) {
                        *file = found;
                    }
                }
            }
        }
        self.epoch += 1;
        self.revision += 1;
        self.stale.clear();
        self.waiting.clear();
        self.job_path = path.map(Path::to_path_buf);
        self.dirty = false;
        self.undo.clear();
        self.redo.clear();
        self.docs.clear();
        self.pages.clear();
        self.page_order.clear();
        self.page_errors.clear();
        // Pages of the last takeoff still being read are dropped when they arrive.
        self.loading.clear();
        self.counting.clear();
        self.finding = None;
        // A dialog or found list of the last takeoff must not be applied to this one.
        self.dialog = None;
        self.ai.found.clear();
        self.ai.found_left_out.clear();
        self.saved_here = false;
        self.naming = None;
        self.overlapping = None;
        self.tagging = None;
        self.diffs.clear();
        self.diff_failed.clear();
        self.tweaking = false;
        self.selected_region = None;
        self.current = None;
        self.rename = None;
        self.active = self.job.items.first().map(|i| i.id);
        self.selected = None;
        if let Some(first) = self.job.sheets.first().map(|s| s.id) {
            self.show_sheet(first);
        }
    }

    pub fn save_job(&mut self, path: &Path) -> bool {
        match self.write_job(path) {
            Ok(()) => {
                self.say(format!("Saved {}", self.place(path)));
                true
            }
            Err(e) => {
                self.say(format!("NOT saved: {e}"));
                false
            }
        }
    }

    fn write_job(&mut self, path: &Path) -> Result<(), String> {
        // How the list is filtered and grouped goes into the file, not into the job being
        // worked on: there it would make an undo step of every letter typed in the filter.
        let mut saved = self.job.clone();
        saved.list = self.list.layout();
        saved.save(path).map_err(|e| e.to_string())?;
        self.job_path = Some(path.to_path_buf());
        self.saved_here = true;
        self.dirty = false;
        Ok(())
    }

    /// Save the takeoff by itself where the platform asks for it: some seconds after a
    /// change, and at once when the window is left. A takeoff not yet saved anywhere is
    /// given a name of its own beside its first drawing.
    fn autosave(&mut self, ctx: &egui::Context) {
        let (Some(every), true) = (self.platform.autosave, self.platform.folder.is_some()) else {
            return;
        };
        let (now, in_front) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
        let left = self.in_front && !in_front;
        self.in_front = in_front;
        if !self.dirty || self.job.sheets.is_empty() {
            self.unsaved_since = None;
            return;
        }
        let since = *self.unsaved_since.get_or_insert(now);
        // Not in the middle of something: a drag, a value being typed, a question open, a
        // name being given to it.
        let busy =
            self.view.pressed || self.tweaking || self.dialog.is_some() || self.browser.is_some();
        if busy && !left {
            return;
        }
        let due = since + every;
        if !left && now < due {
            ctx.request_repaint_after_secs((due - now) as f32);
            return;
        }
        self.unsaved_since = None;
        self.save_itself();
    }

    /// Where the app keeps its own folder, the folder the takeoff's files are in: beside the
    /// takeoff, or beside its first drawing, or the app's folder itself.
    pub(crate) fn job_folder(&self) -> Option<PathBuf> {
        let folder = self.platform.folder.clone()?;
        let drawing = self.job.sheets.first().map(|s| s.file.as_path());
        Some(
            self.job_path
                .as_deref()
                .or(drawing)
                .and_then(Path::parent)
                .filter(|d| d.starts_with(&folder) && d.is_dir())
                .map_or(folder, Path::to_path_buf),
        )
    }

    /// Save the takeoff without asking where: under its own name, or under one of its own
    /// making beside its first drawing. Where the app keeps its own folder.
    pub fn save_itself(&mut self) -> bool {
        let Some(dir) = self.job_folder() else {
            return false;
        };
        let path = self.job_path.clone().unwrap_or_else(|| {
            fresh_name(
                &dir,
                &format!("Takeoff {}", today()),
                self.platform.takeoff_extension(),
            )
        });
        match self.write_job(&path) {
            Ok(()) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                self.say(format!("Saved as {}", name.unwrap_or_default()));
                true
            }
            Err(e) => {
                self.say(format!("NOT saved: {e}"));
                false
            }
        }
    }

    /// Whether the takeoff is saved without being asked, so nothing is lost by leaving it.
    pub(crate) fn saves_itself(&self) -> bool {
        self.platform.autosave.is_some() && self.platform.folder.is_some()
    }

    /// Put the takeoff away and start an empty one. Where the takeoff saves itself.
    pub fn new_job(&mut self) {
        if self.dirty && !self.job.sheets.is_empty() && !self.save_itself() {
            return;
        }
        self.take_job(Job::new(), None);
        self.say("A new takeoff. Add its drawings.");
    }

    /// Write a marked-up copy of every drawing into `dir`.
    pub fn export_marked(&mut self, dir: &Path) {
        match takeoff::markup::export(&self.job, dir) {
            Ok(files) => self.say(format!(
                "Wrote {} to {}",
                count(files.len(), "marked-up PDF"),
                self.place(dir)
            )),
            Err(e) => self.say(format!("Couldn't write the marked-up PDFs: {e}")),
        }
    }

    pub fn export_csv(&mut self, path: &Path) {
        match std::fs::write(path, self.job.csv()) {
            Ok(()) => self.say(format!("Exported {}", self.place(path))),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
    }

    /// Write the quantities as a flat list for Accubid to import.
    pub fn export_accubid(&mut self, path: &Path) {
        match std::fs::write(path, self.job.accubid_csv()) {
            Ok(()) => self.say(format!(
                "Exported {}. In Accubid's import, say which column is which.",
                self.place(path)
            )),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
    }

    /// Whether closing now asks about unsaved work first.
    pub fn asks_to_close(&self) -> bool {
        self.dirty && !self.allow_close
    }

    fn title(&self) -> String {
        let name = self
            .job_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(
                || "Untitled".to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
        format!("{name}{} — StubUp", if self.dirty { " *" } else { "" })
    }
}

/// A job's summary with its rows found by item and sheet without going through them all: the
/// takeoff list looks up every item on every sheet, every frame.
pub(crate) struct Totals {
    pub summary: Arc<Summary>,
    /// Where each item's row for a sheet is, in each of the summary's lists.
    counts: HashMap<(u64, u64), usize>,
    lengths: HashMap<(u64, u64), usize>,
    areas: HashMap<(u64, u64), usize>,
    /// Each item's rows in the count, length and area lists, in order.
    rows: HashMap<u64, [Vec<usize>; 3]>,
}

impl Totals {
    fn new(summary: Summary) -> Totals {
        let mut rows: HashMap<u64, [Vec<usize>; 3]> = HashMap::new();
        let mut index = |list: usize, keys: Vec<(u64, u64)>| {
            let mut at = HashMap::with_capacity(keys.len());
            for (i, (item, sheet)) in keys.into_iter().enumerate() {
                // The first row, as a search from the start would find.
                at.entry((item, sheet)).or_insert(i);
                rows.entry(item).or_default()[list].push(i);
            }
            at
        };
        let counts = index(
            0,
            summary.counts.iter().map(|r| (r.item, r.sheet)).collect(),
        );
        let lengths = index(
            1,
            summary.lengths.iter().map(|r| (r.item, r.sheet)).collect(),
        );
        let areas = index(2, summary.areas.iter().map(|r| (r.item, r.sheet)).collect());
        Totals {
            summary: Arc::new(summary),
            counts,
            lengths,
            areas,
            rows,
        }
    }

    pub fn count(&self, item: u64, sheet: u64) -> Option<&CountRow> {
        self.counts
            .get(&(item, sheet))
            .map(|i| &self.summary.counts[*i])
    }

    pub fn length(&self, item: u64, sheet: u64) -> Option<&LengthRow> {
        self.lengths
            .get(&(item, sheet))
            .map(|i| &self.summary.lengths[*i])
    }

    pub fn area(&self, item: u64, sheet: u64) -> Option<&AreaRow> {
        self.areas
            .get(&(item, sheet))
            .map(|i| &self.summary.areas[*i])
    }

    /// An item's rows in one of the lists, in order.
    fn rows_of(&self, item: u64, list: usize) -> &[usize] {
        self.rows.get(&item).map_or(&[], |r| r[list].as_slice())
    }

    pub fn length_rows(&self, item: u64) -> impl Iterator<Item = &LengthRow> {
        self.rows_of(item, 1)
            .iter()
            .map(|i| &self.summary.lengths[*i])
    }

    /// As [`Summary::count_total`].
    pub fn count_total(&self, item: u64) -> usize {
        let rows = self.rows_of(item, 0).iter();
        rows.map(|i| self.summary.counts[*i].total).sum()
    }

    /// As [`Summary::length_total`], adding up in the same order.
    pub fn length_total(&self, item: u64) -> (f64, usize) {
        self.length_rows(item)
            .fold((0.0, 0), |(sum, missing), r| match r.length {
                Some(v) => (sum + v, missing),
                None => (sum, missing + 1),
            })
    }

    /// As [`Summary::area_total`], adding up in the same order.
    pub fn area_total(&self, item: u64) -> (f64, usize) {
        let rows = self
            .rows_of(item, 2)
            .iter()
            .map(|i| &self.summary.areas[*i]);
        rows.fold((0.0, 0), |(sum, missing), r| match r.quantity {
            Some(v) => (sum + v, missing),
            None => (sum, missing + 1),
        })
    }

    /// Whether an item has anything counted or measured on a sheet. A summary has one row
    /// for an item and sheet at most.
    pub fn on_sheet(&self, item: u64, sheet: u64) -> bool {
        self.count(item, sheet)
            .is_some_and(|r| r.total + r.excluded + r.outside > 0)
            || self.length(item, sheet).is_some_and(|r| r.runs > 0)
            || self.area(item, sheet).is_some_and(|r| r.shapes > 0)
    }
}

fn takeoff_dist(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
        self.poll();
        files::events(self);
        self.autosave(ctx);
        // Settings kept in the app's own file are written when they change.
        if let Some(mut file) = self.settings.take() {
            eframe::App::save(self, &mut file);
            eframe::Storage::flush(&mut file);
            self.settings = Some(file);
        }
        // Closing with unsaved work asks first.
        if ctx.input(|i| i.viewport().close_requested()) && self.asks_to_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::ConfirmClose);
        }
        let title = self.title();
        if self.title_shown.as_ref() != Some(&title) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title_shown = Some(title);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(DARK_KEY, self.dark.to_string());
        storage.set_string(KEYS_KEY, self.keys.to_text());
        storage.set_string(PENCIL_KEY, self.touch.mode.to_text().to_string());
        storage.set_string(BARS_KEY, self.bars.to_text());
        storage.set_string(TEXT_KEY, self.text_size.label().to_string());
        storage.set_string(CLOUD_KEY, self.in_cloud.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.platform.touch {
            self.touch.track(ui);
            // Three fingers swept left undo and right redo, as everywhere on the system.
            let swipe = self.touch.take_swipe();
            if self.dialog.is_none() && self.browser.is_none() {
                match swipe {
                    Some(touch::Swipe::Left) => self.undo(),
                    Some(touch::Swipe::Right) => self.redo(),
                    None => {}
                }
            }
            // Held upright there is not room for the sheet and both lists: the takeoff list
            // is put away when the window becomes narrow, and can be brought back.
            let width = ui.ctx().content_rect().width();
            let narrow = width < 900.0;
            if narrow && !self.narrow {
                self.show_list = false;
            }
            self.narrow = narrow;
            let compact = width < COMPACT;
            if compact && !self.compact {
                // The sheet first: the lists come up over it when asked for.
                self.show_sheets = false;
                self.show_list = false;
            } else if !compact && self.compact {
                self.show_sheets = true;
            }
            self.compact = compact;
        }
        panels::shortcuts(self, ui);
        panels::edges(ui);
        // A screen that is touched has its own rows of buttons. With a pointer, the toolbars:
        // along the top and bottom from side to side, and at the sides next to the sheet,
        // inside the lists.
        if self.platform.touch {
            panels::top(self, ui);
        }
        panels::dock(self, ui, bars::Edge::Top);
        panels::status(self, ui);
        panels::dock(self, ui, bars::Edge::Bottom);
        panels::sheets(self, ui);
        ai::panel(self, ui);
        panels::items(self, ui);
        panels::dock(self, ui, bars::Edge::Left);
        panels::dock(self, ui, bars::Edge::Right);
        let sheet = egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE.fill(if self.platform.touch || theme::desktop(ui.ctx()) {
                    theme::BACKGROUND
                } else {
                    egui::Color32::from_gray(if self.dark { 44 } else { 70 })
                }),
            )
            .show(ui, |ui| canvas::show(self, ui));
        self.bar_move.sheet = Some(sheet.response.rect);
        panels::moving_bar(self, ui);
        panels::over_sheet(self, ui);
        panels::dialogs(self, ui);
        panels::settings(self, ui);
        if self.platform.touch {
            panels::scale_window(self, ui);
            panels::share_window(self, ui);
        }
        files::browser(self, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_dated() {
        assert_eq!(civil(0), "1970-01-01");
        assert_eq!(civil(59), "1970-03-01");
        assert_eq!(civil(11_016), "2000-02-29");
        assert_eq!(civil(20_798), "2026-12-11");
    }

    #[test]
    fn moved_drawings_are_found_by_the_end_of_their_path() {
        let dir = std::env::temp_dir().join(format!("stubup-refind-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Job 12")).unwrap();
        let there = dir.join("Job 12").join("E-101.pdf");
        std::fs::write(&there, b"x").unwrap();
        // Where the app's folder used to be.
        let old =
            Path::new("/var/mobile/Containers/Data/Application/OLD/Documents/Job 12/E-101.pdf");
        assert_eq!(refind(&dir, None, old), Some(there.clone()));
        assert_eq!(refind(&dir, None, &there), None, "it is where it says");
        assert_eq!(refind(&dir, None, Path::new("/elsewhere/E-999.pdf")), None);
        // Another job's drawing of the same name is not taken for it: the folder it was in
        // must match too, unless it is beside the takeoff itself.
        std::fs::write(dir.join("E-101.pdf"), b"other").unwrap();
        let other = Path::new("/old/Job 99/E-101.pdf");
        assert_eq!(refind(&dir, None, other), None);
        assert_eq!(
            refind(&dir, Some(&dir.join("Job 12")), other),
            Some(there.clone())
        );
        // Names not taken yet.
        assert_eq!(
            fresh_name(&dir, "Takeoff", "json"),
            dir.join("Takeoff.json")
        );
        std::fs::write(dir.join("Takeoff.json"), b"{}").unwrap();
        assert_eq!(
            fresh_name(&dir, "Takeoff", "json"),
            dir.join("Takeoff (2).json")
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
