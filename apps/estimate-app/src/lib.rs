//! The takeoff viewer: open a set of drawings, count symbols, correct the counts by hand, set
//! each sheet's scale and measure runs. All takeoff logic lives in the `takeoff` crate; this
//! crate shows pages (rendered by PdfCraft's renderer) and turns clicks into edits of the job.

mod canvas;
mod panels;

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
    job::{Job, MarkEdit, ScaleSource, Symbol},
    runs::{RunIndex, TraceOptions, lines},
    scale::Unit,
    snap::Snapper,
    symbol::{Hit, PageIndex, Rotation, find, template_from_region},
};

pub use canvas::View;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Pan, and select a measured run to delete it.
    Select,
    /// Drag a box around a symbol to count it on every sheet.
    Symbol,
    /// Click to add a missed symbol, or click a hit to stop counting it.
    Count,
    /// Click along a run to measure it.
    Measure,
    /// Click a line to take its connected run.
    Trace,
    /// Click two points a known distance apart to set the sheet's scale.
    Calibrate,
}

impl Tool {
    pub const ALL: [Tool; 6] = [
        Tool::Select,
        Tool::Symbol,
        Tool::Count,
        Tool::Measure,
        Tool::Trace,
        Tool::Calibrate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Symbol => "Pick symbol",
            Tool::Count => "Add / remove",
            Tool::Measure => "Measure",
            Tool::Trace => "Trace run",
            Tool::Calibrate => "Calibrate",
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
                "Click a missed symbol to add it. Click a counted symbol to stop counting it; click again to restore."
            }
            Tool::Measure => {
                "Click along the run; double-click or Enter to finish. Backspace undoes a point, Esc cancels, Shift keeps lines square, Alt turns snapping off."
            }
            Tool::Trace => "Click a line to take the whole connected run it belongs to.",
            Tool::Calibrate => {
                "Click the two ends of a known distance (a dimension or the scale bar), then type its real length."
            }
        }
    }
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
    /// The window was asked to close with unsaved changes.
    ConfirmClose,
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

/// A page ready for takeoff.
#[derive(Clone)]
pub struct Loaded {
    pub page: Arc<Page>,
    pub snapper: Arc<Snapper>,
}

struct Doc {
    pool: RenderPool,
    bytes: Arc<Vec<u8>>,
}

enum Msg {
    Page {
        sheet: u64,
        result: Result<Loaded, String>,
    },
    Hits {
        item: u64,
        sheet: u64,
        generation: u64,
        result: Result<Vec<Hit>, String>,
    },
}

/// Extracted pages kept in memory; large sheets hold millions of segments.
const PAGE_CACHE: usize = 4;
const UNDO_LIMIT: usize = 100;
/// Where the dark-sheet preference is kept between runs.
pub const DARK_KEY: &str = "dark-sheet";

pub struct App {
    pub job: Job,
    pub job_path: Option<PathBuf>,
    pub dirty: bool,
    undo: Vec<Job>,
    redo: Vec<Job>,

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
    /// The name being edited in the sheet or takeoff list, if any.
    pub rename: Option<Rename>,
    /// Show sheets light-on-dark.
    pub dark: bool,
    scale_text: String,
    scale_text_for: Option<u64>,
    allow_close: bool,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Count searches in flight: item → (generation, sheets still to come).
    counting: HashMap<u64, (u64, usize)>,
    generation: u64,
    ctx: Option<egui::Context>,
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
            view: View::default(),
            trace_whole_style: false,
            measure: Vec::new(),
            calibrate: Vec::new(),
            dialog: None,
            selected: None,
            status: String::new(),
            rename: None,
            dark: false,
            scale_text: String::new(),
            scale_text_for: None,
            allow_close: false,
            tx,
            rx,
            counting: HashMap::new(),
            generation: 0,
            ctx: None,
        }
    }

    /// Give background work a way to wake the window.
    pub fn set_context(&mut self, ctx: &egui::Context) {
        self.ctx = Some(ctx.clone());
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
                    self.undo.push(before);
                    if self.undo.len() > UNDO_LIMIT {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                    self.dirty = true;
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

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn after_history(&mut self) {
        self.dirty = true;
        self.selected = None;
        self.rename = None;
        // Searches in flight would write into the restored state.
        self.counting.clear();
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
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.job, prev));
            self.after_history();
            self.say("Undone");
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.job, next));
            self.after_history();
            self.say("Redone");
        }
    }

    // ---- drawings ----

    fn doc(&mut self, file: &Path) -> Result<&Doc, String> {
        if !self.docs.contains_key(file) {
            let bytes = Arc::new(takeoff::read(file).map_err(|e| e.to_string())?);
            let pool = RenderPool::new(bytes.clone(), 2, RenderConfig::default());
            self.docs.insert(file.to_path_buf(), Doc { pool, bytes });
        }
        self.docs
            .get(file)
            .ok_or_else(|| "the drawing is not open".to_string())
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
        let before = self.job.sheets.len();
        self.edit(|job| {
            for (file, pages) in &found {
                for page in 0..*pages {
                    job.add_sheet(file, page, &sheet_name(file, page, *pages));
                }
            }
            Ok(())
        });
        let added = self.job.sheets.len() - before;
        if let Some(p) = problems.first() {
            self.say(format!("Couldn't open {p}"));
        } else {
            self.say(format!("Added {added} sheet(s)"));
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
        self.load_page(id);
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
        std::thread::spawn(move || {
            let result = Document::open(bytes)
                .map_err(takeoff::TakeoffError::from)
                .and_then(|doc| takeoff::extract_page(&doc, index))
                .map(|page| Loaded {
                    snapper: Arc::new(Snapper::new(&page)),
                    page: Arc::new(page),
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Page { sheet, result });
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Take in finished background work. Called every frame.
    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Page { sheet, result } => {
                    self.loading.remove(&sheet);
                    match result {
                        Ok(loaded) => {
                            self.pages.insert(sheet, loaded);
                            self.page_order.retain(|s| *s != sheet);
                            self.page_order.push_back(sheet);
                            while self.page_order.len() > PAGE_CACHE {
                                if let Some(old) = self.page_order.pop_front()
                                    && Some(old) != self.current
                                {
                                    self.pages.remove(&old);
                                }
                            }
                        }
                        Err(e) => {
                            self.page_errors.insert(sheet, e);
                        }
                    }
                }
                Msg::Hits {
                    item,
                    sheet,
                    generation,
                    result,
                } => {
                    let Some((current, left)) = self.counting.get_mut(&item) else {
                        continue;
                    };
                    if *current != generation {
                        continue;
                    }
                    *left = left.saturating_sub(1);
                    let done = *left == 0;
                    match result {
                        // Not an undo step of its own: it completes the edit that started it.
                        Ok(hits) => {
                            if self.job.merge_hits(item, sheet, &hits).is_ok() {
                                self.dirty = true;
                            }
                        }
                        Err(e) => self.say(format!("Couldn't search a sheet: {e}")),
                    }
                    if done {
                        self.counting.remove(&item);
                        let total = self.job.summary().count_total(item);
                        let name = self
                            .job
                            .item(item)
                            .map_or(String::new(), |i| i.name.clone());
                        self.say(format!(
                            "{name}: {total} found on {} sheet(s). Use Add / remove to correct the count.",
                            self.job.sheets.len()
                        ));
                    }
                }
            }
        }
    }

    /// Whether background work is still running (pages loading or symbols being counted).
    pub fn busy(&self) -> bool {
        !self.loading.is_empty() || !self.counting.is_empty()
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

    pub fn new_count(&mut self) -> Option<u64> {
        let name = self.numbered("Count");
        let id = self.edit(|job| Ok(job.add_count(&name)));
        self.active = id.or(self.active);
        id
    }

    pub fn new_length(&mut self) -> Option<u64> {
        let name = self.numbered("Length");
        let id = self.edit(|job| Ok(job.add_length(&name)));
        self.active = id.or(self.active);
        id
    }

    /// The active item if it is of the wanted kind; otherwise a new one.
    fn active_of(&mut self, count: bool) -> Option<u64> {
        let fits = |app: &App, id: u64| app.job.item(id).is_some_and(|i| i.is_count() == count);
        match self.active {
            Some(id) if fits(self, id) => Some(id),
            _ if count => self.new_count(),
            _ => self.new_length(),
        }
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

    /// Name one measurement ("Feeder to MCC-1"); an empty name clears it.
    pub fn name_run(&mut self, item: u64, run: u64, name: &str) {
        self.edit(|job| job.name_run(item, run, name));
    }

    /// Show sheets light-on-dark, or as drawn.
    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            self.view.redraw();
        }
    }

    pub fn remove_item(&mut self, id: u64) {
        self.edit(|job| {
            job.remove_item(id);
            Ok(())
        });
        self.counting.remove(&id);
        if self.active == Some(id) {
            self.active = None;
        }
        self.selected = None;
    }

    /// Choosing a tool also picks an item it can work on, if the active one can't.
    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.measure.clear();
        self.calibrate.clear();
        let want_count = match tool {
            Tool::Symbol | Tool::Count => Some(true),
            Tool::Measure | Tool::Trace => Some(false),
            _ => None,
        };
        if let Some(count) = want_count
            && !self
                .active
                .and_then(|id| self.job.item(id))
                .is_some_and(|i| i.is_count() == count)
        {
            self.active = self
                .job
                .items
                .iter()
                .find(|i| i.is_count() == count)
                .map(|i| i.id);
        }
        self.say(tool.hint());
    }

    // ---- counting ----

    /// Make the linework inside `rect` on the current sheet the active count item's symbol and
    /// count it on every sheet.
    pub fn pick_symbol(&mut self, rect: Rect) {
        let (Some(sheet), Some(loaded)) = (self.current, self.page().cloned()) else {
            return;
        };
        // A new symbol is a new item unless the active count item has no symbol yet.
        let reuse = self.active.filter(|id| {
            self.job
                .item(*id)
                .and_then(|i| i.count())
                .is_some_and(|c| c.symbol.is_none())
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
            tolerance: 0.6,
            min_score: 0.9,
            rotation: Rotation::Any,
            mirror: false,
            strokes_only: false,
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

    /// Search every sheet for a count item's symbol, in the background.
    pub fn start_count(&mut self, item: u64) {
        let Some(symbol) = self
            .job
            .item(item)
            .and_then(|i| i.count())
            .and_then(|c| c.symbol.clone())
        else {
            self.say("Pick a symbol first: choose Pick symbol and drag a box around one.");
            return;
        };
        if self.job.sheets.is_empty() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        type Task = (u64, PathBuf, usize, Option<Arc<Page>>);
        let tasks: Vec<Task> = self
            .job
            .sheets
            .iter()
            .map(|s| {
                let cached = self.pages.get(&s.id).map(|l| l.page.clone());
                (s.id, s.file.clone(), s.page, cached)
            })
            .collect();
        self.counting.insert(item, (generation, tasks.len()));
        let workers = tasks.len().min(4);
        let queue = Arc::new(Mutex::new(tasks));
        let symbol = Arc::new(symbol);
        for _ in 0..workers {
            let (queue, symbol, tx, ctx) = (
                queue.clone(),
                symbol.clone(),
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
                    let page = match cached {
                        Some(p) => Ok(p),
                        None => (|| {
                            if !open.contains_key(&file) {
                                open.insert(file.clone(), takeoff::open(&file)?);
                            }
                            let doc = open
                                .get(&file)
                                .ok_or(takeoff::TakeoffError::NoSuchPage(index))?;
                            takeoff::extract_page(doc, index).map(Arc::new)
                        })(),
                    };
                    let result = page
                        .map(|page| {
                            let index = PageIndex::with_filter(&page, symbol.strokes_only);
                            find(&index, &symbol.template, &symbol.options())
                        })
                        .map_err(|e: takeoff::TakeoffError| e.to_string());
                    let _ = tx.send(Msg::Hits {
                        item,
                        sheet,
                        generation,
                        result,
                    });
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                }
            });
        }
        self.say("Counting…");
    }

    /// A click with the Add / remove tool.
    pub fn click_count(&mut self, at: Point) {
        let (Some(sheet), Some(item)) = (self.current, self.active_of(true)) else {
            return;
        };
        if let Some(edit) = self.edit(|job| job.toggle_mark(item, sheet, at)) {
            self.say(match edit {
                MarkEdit::Added => "Added to the count",
                MarkEdit::Removed => "Removed",
                MarkEdit::Excluded => "No longer counted (click it again to restore)",
                MarkEdit::Restored => "Counted again",
            });
        }
    }

    // ---- measuring ----

    /// Finish the measurement being drawn and add it to the active length item.
    pub fn finish_measure(&mut self) {
        let mut points = std::mem::take(&mut self.measure);
        points.dedup_by(|a, b| takeoff_dist(*a, *b) < 0.05);
        if points.len() < 2 {
            return;
        }
        let (Some(sheet), Some(item)) = (self.current, self.active_of(false)) else {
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
        let s = self.job.summary();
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
        let index = RunIndex::new(&loaded.page);
        let Some(seed) = index.pick(at, radius) else {
            self.say("No stroked line there. Lines drawn as filled outlines can't be traced; use Measure.");
            return;
        };
        let ids = if self.trace_whole_style {
            index.same_style(seed)
        } else {
            index.trace(seed, &TraceOptions::default())
        };
        let paths: Vec<Vec<Point>> = lines(&loaded.page, ids)
            .into_iter()
            .map(|l| l.to_vec())
            .collect();
        let Some(item) = self.active_of(false) else {
            return;
        };
        if self
            .edit(|job| job.add_run(item, sheet, paths, true))
            .is_some()
        {
            self.say_run_added(item, sheet);
        }
    }

    pub fn delete_selected(&mut self) {
        if let Some((item, run)) = self.selected.take() {
            self.edit(|job| {
                job.remove_run(item, run);
                Ok(())
            });
            self.say("Measurement removed");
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
            self.say(format!("Scale set on {} sheet(s)", sheets.len()));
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
            self.say(format!("Scale calibrated on {} sheet(s)", sheets.len()));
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

    pub fn open_job(&mut self, path: &Path) {
        match Job::load(path) {
            Ok(job) => {
                self.job = job;
                self.job_path = Some(path.to_path_buf());
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.pages.clear();
                self.page_order.clear();
                self.page_errors.clear();
                self.counting.clear();
                self.current = None;
                self.rename = None;
                self.active = self.job.items.first().map(|i| i.id);
                self.selected = None;
                if let Some(first) = self.job.sheets.first().map(|s| s.id) {
                    self.show_sheet(first);
                }
                self.say(format!("Opened {}", path.display()));
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    pub fn save_job(&mut self, path: &Path) -> bool {
        match self.job.save(path) {
            Ok(()) => {
                self.job_path = Some(path.to_path_buf());
                self.dirty = false;
                self.say(format!("Saved {}", path.display()));
                true
            }
            Err(e) => {
                self.say(e.to_string());
                false
            }
        }
    }

    pub fn export_csv(&mut self, path: &Path) {
        match std::fs::write(path, self.job.csv()) {
            Ok(()) => self.say(format!("Exported {}", path.display())),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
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
        format!("{name}{} — Takeoff", if self.dirty { " *" } else { "" })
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
        // Closing with unsaved work asks first.
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::ConfirmClose);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title()));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(DARK_KEY, self.dark.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        panels::shortcuts(self, ui);
        panels::top(self, ui);
        panels::status(self, ui);
        panels::sheets(self, ui);
        panels::items(self, ui);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE.fill(egui::Color32::from_gray(if self.dark { 44 } else { 70 })),
            )
            .show(ui, |ui| canvas::show(self, ui));
        panels::dialogs(self, ui);
    }
}
