//! The tools the assistant works with: what each is called, what it takes, and what it does to
//! the takeoff. Every change goes through [`App::edit`], so it is one undo step like a click.
//!
//! A tool that needs a sheet's linework reads it on another thread and comes back to the
//! window's thread to change the takeoff; one that starts a count answers when it is done.

use std::{
    collections::HashMap,
    ops::Deref,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind, Tile};
use serde_json::{Value, json};
use takeoff::{
    Page, Point, Rect,
    discover::{Cluster, clusters},
    grid::SegGrid,
    job::{Job, Kind, Outline, RegionKind, Symbol, path_length},
    runs::{RunIndex, TraceOptions, lines, polylines, style_totals},
    snap::{SnapKind, Snapper},
    symbol::{Rotation, template_from_region},
};

use crate::{
    App, FoundSymbol, MIN_SCORE, Msg, TOLERANCE,
    ai::{Call, Pending, Reply},
    ai_image::{Picture, grid_step},
    count, fmt_length, search_symbols,
};

/// Pages kept for the next tool call.
const PAGE_CACHE: usize = 3;
/// The most lines of text or linework one answer lists.
const LIST_LIMIT: usize = 150;

// ---- what the tools are ----

pub(crate) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

/// The tool list, as MCP's `tools/list` gives it.
pub fn definitions() -> Vec<Value> {
    let mut tools = looking_and_measuring();
    tools.extend(crate::ai_read::definitions());
    tools.extend(crate::ai_job::definitions());
    tools
}

/// The tools for looking at sheets, counting symbols, measuring runs, scales and regions.
fn looking_and_measuring() -> Vec<Value> {
    let sheet = json!({"type": "integer", "description": "A sheet's id, from get_takeoff"});
    let rect = |what: &str| {
        json!({"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
            "description": format!("{what}, as [x0, y0, x1, y1] in points")})
    };
    let point = |what: &str| {
        json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2,
            "description": format!("{what}, as [x, y] in points")})
    };
    vec![
        tool(
            "get_takeoff",
            "The takeoff as it stands: the sheets with their ids, scales and zones, the sheet on screen, the items with their quantities by sheet, and the regions. Call this first.",
            json!({}),
            &[],
        ),
        tool(
            "sheet_info",
            "What a sheet is made of: its size in points, whether it is vector linework or a scan, the scales written on it, its line styles with the length drawn in each (for telling conduit from walls), and its layers.",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
        tool(
            "view_sheet",
            "A picture of a sheet, or of part of it, with a numbered grid in points and the takeoff drawn on it: counted symbols boxed in their item's colour, runs as coloured lines, regions as thick boxes (red: not counted, green: count only here, blue: zone). Give `rect` to zoom in; small symbols and lettering need it.",
            json!({
                "sheet": sheet,
                "rect": rect("The part of the sheet to show; the whole sheet if left out"),
                "grid": {"type": "boolean", "description": "Draw the numbered grid (default true)"},
                "takeoff": {"type": "boolean", "description": "Draw the takeoff on it (default true)"},
            }),
            &["sheet"],
        ),
        tool(
            "sheet_text",
            "The text on a sheet, line by line, each with its box in points. Text a CAD program exported as linework is not text and is not listed. Use `contains` to search (not case sensitive) and `rect` to look in one place.",
            json!({
                "sheet": sheet,
                "rect": rect("Only text inside this box"),
                "contains": {"type": "string", "description": "Only lines containing this"},
            }),
            &["sheet"],
        ),
        tool(
            "find_lines",
            "The long straight lines on a sheet with exact end points, longest first: borders, title block lines, match lines, grid lines, scale bars, long conduit runs. Dashes along one line are joined, and `pieces` says how many there were. Use `rect` and a smaller `min_length` to look at one place.",
            json!({
                "sheet": sheet,
                "min_length": {"type": "number", "description": "Shortest line to list, in points (default: a fifth of the sheet's shorter side)"},
                "rect": rect("Only lines wholly inside this box"),
                "gap": {"type": "number", "description": "Join pieces along one line that are no further apart than this, in points (default 6)"},
            }),
            &["sheet"],
        ),
        tool(
            "find_symbols",
            "Look through every sheet for shapes that repeat. Returns a picture of them, each with its number, and for each how often it occurs and where one example is. It is a list of candidates: lettering drawn as lines and other repeated linework show up too. Add the real ones with add_symbols. This can take a while on big sets.",
            json!({}),
            &[],
        ),
        tool(
            "add_symbols",
            "Add symbols from the last find_symbols as count items, each with the name you give it. One undo step.",
            json!({"symbols": {"type": "array", "items": {"type": "object", "properties": {
                "id": {"type": "integer", "description": "The symbol's number from find_symbols"},
                "name": {"type": "string", "description": "What it is: 'Duplex receptacle'"},
            }, "required": ["id", "name"]}}}),
            &["symbols"],
        ),
        tool(
            "count_symbol",
            "Count a symbol on every sheet from one copy of it: the linework inside `rect` on `sheet` becomes a new count item's symbol. Make the box tight around one copy on a plan. Answers with the count by sheet once every sheet is searched.",
            json!({
                "sheet": sheet,
                "rect": rect("A tight box around one copy of the symbol"),
                "name": {"type": "string", "description": "What it is"},
            }),
            &["sheet", "rect", "name"],
        ),
        tool(
            "count_text",
            "Count a tag written on the sheets, such as LP-1, on every sheet, as a new count item.",
            json!({
                "text": {"type": "string"},
                "whole_word": {"type": "boolean", "description": "Don't count it inside a longer word: 52 inside 152 (default true)"},
            }),
            &["text"],
        ),
        tool(
            "trace_run",
            "Measure a run by following the drawing: the connected linework under `at` (it follows touching ends and tees, not crossings), or with `whole_style` every line on the sheet drawn in that line's style. It is added to the length item named `item`, which is made if there is none. Answers with its length and box: check the box is the run you meant.",
            json!({
                "sheet": sheet,
                "at": point("A point on the run's line"),
                "item": {"type": "string", "description": "The length item's name: '3/4 in EMT'"},
                "whole_style": {"type": "boolean", "description": "Take every line of that style on the sheet (default false)"},
            }),
            &["sheet", "at", "item"],
        ),
        tool(
            "measure_run",
            "Measure a run through points you give, in order. Each point is snapped onto the drawing: to a line end, a crossing or the nearest line within `radius`. It is added to the length item named `item`, which is made if there is none. Answers with the points as snapped and the length.",
            json!({
                "sheet": sheet,
                "points": {"type": "array", "minItems": 2, "items": point("A point along the run")},
                "item": {"type": "string", "description": "The length item's name"},
                "snap": {"type": "boolean", "description": "Snap the points to the linework (default true)"},
                "radius": {"type": "number", "description": "How far a point may be moved to snap, in points (default 5)"},
            }),
            &["sheet", "points", "item"],
        ),
        tool(
            "set_scale",
            "Set sheets' scale from text as written on a drawing: 1/8in=1ft, 1\"=20', 1:100.",
            json!({
                "scale": {"type": "string"},
                "sheets": {"type": "array", "items": {"type": "integer"}, "description": "Sheet ids; every sheet if left out"},
            }),
            &["scale"],
        ),
        tool(
            "calibrate",
            "Set the scale from two points on a sheet and the real distance between them: the ends of a scale bar or of a dimension. Safer than a scale note when the PDF may have been printed at another size.",
            json!({
                "sheet": sheet,
                "a": point("One end"),
                "b": point("The other end"),
                "length": {"type": "string", "description": "The real distance: 10ft, 25'-6\", 3m"},
                "apply_to": {"type": "string", "enum": ["sheet", "file", "all"], "description": "This sheet (default), every sheet of the same PDF, or every sheet"},
                "snap": {"type": "boolean", "description": "Snap the two points to the linework (default true)"},
            }),
            &["sheet", "a", "b", "length"],
        ),
        tool(
            "add_region",
            "Draw a rectangular region on a sheet. 'exclude': found symbols and tags inside are not counted (a legend, a title block, what is beyond a match line). 'only': those outside every such box on the sheet are not counted. 'zone': what is inside is reported under the zone `name`.",
            json!({
                "sheet": sheet,
                "rect": rect("The region"),
                "kind": {"type": "string", "enum": ["exclude", "only", "zone"]},
                "name": {"type": "string", "description": "The zone's name, for kind 'zone'"},
            }),
            &["sheet", "rect", "kind"],
        ),
        tool(
            "remove_region",
            "Remove a region by its id.",
            json!({"region": {"type": "integer"}}),
            &["region"],
        ),
        tool(
            "remove_item",
            "Remove a takeoff item and everything counted or measured in it.",
            json!({"item": {"type": "integer"}}),
            &["item"],
        ),
        tool(
            "show_sheet",
            "Put a sheet on screen in StubUp's window, for the user to look at.",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
    ]
}

/// A tool call in a few words, for the panel.
pub fn describe(name: &str, args: &Value) -> String {
    let mut text = name.replace('_', " ");
    // Read as `key: value`, not JSON: strings without their quotes.
    let args = match args {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => format!("{k}: {s}"),
                other => format!("{k}: {other}"),
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    // A dash between the tool and what it was given: "set scale — scale: 1/8in=1ft".
    if !args.is_empty() {
        text.push_str(" — ");
        text.extend(args.chars().take(90));
        if args.chars().count() > 90 {
            text.push('…');
        }
    }
    text
}

// ---- reading arguments ----

pub(crate) fn point_of(v: &Value) -> Option<Point> {
    let a = v.as_array()?;
    let p = [a.first()?.as_f64()?, a.get(1)?.as_f64()?];
    (a.len() == 2 && p.iter().all(|c| c.is_finite())).then_some(p)
}

pub(crate) fn rect_of(v: &Value) -> Option<Rect> {
    let a = v.as_array()?;
    if a.len() != 4 {
        return None;
    }
    let n: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
    (n.len() == 4 && n.iter().all(|c| c.is_finite())).then(|| {
        [
            n[0].min(n[2]),
            n[1].min(n[3]),
            n[0].max(n[2]),
            n[1].max(n[3]),
        ]
    })
}

pub(crate) struct Args<'a>(pub(crate) &'a Value);

impl Args<'_> {
    pub(crate) fn id(&self, key: &str) -> Result<u64, String> {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("`{key}` must be an id (a whole number)"))
    }

    pub(crate) fn text(&self, key: &str) -> Result<String, String> {
        match self.0.get(key).and_then(Value::as_str).map(str::trim) {
            Some(s) if !s.is_empty() => Ok(s.to_string()),
            _ => Err(format!("`{key}` must be text")),
        }
    }

    /// Text that names something in the takeoff: an item, a sheet, a zone, a measurement.
    pub(crate) fn name(&self, key: &str) -> Result<String, String> {
        let text = self.text(key)?;
        plain(key, &text)?;
        Ok(text)
    }

    pub(crate) fn point(&self, key: &str) -> Result<Point, String> {
        self.0
            .get(key)
            .and_then(point_of)
            .ok_or_else(|| format!("`{key}` must be a point: [x, y]"))
    }

    pub(crate) fn rect(&self, key: &str) -> Result<Rect, String> {
        self.0
            .get(key)
            .and_then(rect_of)
            .ok_or_else(|| format!("`{key}` must be a rectangle: [x0, y0, x1, y1]"))
    }

    /// A rectangle that may be left out.
    pub(crate) fn maybe_rect(&self, key: &str) -> Result<Option<Rect>, String> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.rect(key).map(Some),
        }
    }

    pub(crate) fn flag(&self, key: &str, default: bool) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    pub(crate) fn number(&self, key: &str) -> Option<f64> {
        self.0
            .get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
    }
}

/// Refuse a name with control characters in it, a line break among them. Names are written into
/// the quantities, the exports and the list in the window, where a line break could pass for a
/// row of its own; and the model may have copied them from text in a drawing.
pub(crate) fn plain(key: &str, text: &str) -> Result<(), String> {
    if text.chars().any(char::is_control) {
        return Err(format!(
            "`{key}` must be one line of plain text, without line breaks, tabs or other control characters."
        ));
    }
    Ok(())
}

/// A coordinate as it is written in an answer: to a tenth of a point.
pub(crate) fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub(crate) fn pt(p: Point) -> Value {
    json!([r1(p[0]), r1(p[1])])
}

pub(crate) fn rc(r: Rect) -> Value {
    json!([r1(r[0]), r1(r[1]), r1(r[2]), r1(r[3])])
}

pub(crate) fn inside(p: Point, r: Rect) -> bool {
    p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]
}

// ---- the app's side ----

/// Run an edit, with the reason as text if it could not be made.
pub(crate) fn edited<T>(
    app: &mut App,
    f: impl FnOnce(&mut Job) -> takeoff::Result<T>,
) -> Result<T, String> {
    let status = std::mem::take(&mut app.status);
    match app.edit(f) {
        Some(v) => {
            app.status = status;
            Ok(v)
        }
        None => Err(std::mem::replace(&mut app.status, status)),
    }
}

/// Put the sheet a tool changed on screen, unless the user is in the middle of something.
pub(crate) fn show(app: &mut App, sheet: u64) {
    if app.current != Some(sheet) && !app.drawing() && app.dialog.is_none() {
        app.show_sheet(sheet);
    }
}

pub(crate) fn sheet_name(app: &App, sheet: u64) -> String {
    app.job
        .sheet(sheet)
        .map_or_else(|| format!("sheet {sheet}"), |s| s.name.clone())
}

/// A length on a sheet for an answer: in points, and for real if the sheet has a scale.
pub(crate) fn length_text(app: &App, sheet: u64, points: f64) -> String {
    match app.job.real(sheet, points) {
        Some(v) => format!(
            "{} ({points:.1} pt on the sheet)",
            fmt_length(v, app.job.unit)
        ),
        None => format!("{points:.1} pt on the sheet (the sheet has no scale yet)"),
    }
}

/// A page read for the tools, with the indexes of it that tools search: each is built the first
/// time a tool needs it and kept with the page, so that one call after another on a big sheet
/// does not build them again every time.
#[derive(Clone)]
pub(crate) struct ToolPage {
    pub page: Arc<Page>,
    snapper: Arc<OnceLock<Arc<Snapper>>>,
    runs: Arc<OnceLock<Arc<SegGrid>>>,
    clusters: Arc<OnceLock<Arc<Vec<Cluster>>>>,
}

impl ToolPage {
    fn new(page: Arc<Page>) -> ToolPage {
        ToolPage {
            page,
            snapper: Arc::default(),
            runs: Arc::default(),
            clusters: Arc::default(),
        }
    }

    /// A page the window has on screen or in memory, sharing the indexes it has built.
    fn of(loaded: &crate::Loaded) -> ToolPage {
        ToolPage {
            page: loaded.page.clone(),
            snapper: Arc::new(OnceLock::from(loaded.snapper.clone())),
            runs: loaded.runs.clone(),
            clusters: Arc::default(),
        }
    }

    /// What snaps a point onto the linework.
    pub fn snapper(&self) -> Arc<Snapper> {
        self.snapper
            .get_or_init(|| Arc::new(Snapper::new(&self.page)))
            .clone()
    }

    /// What traces the run under a point.
    pub fn runs(&self) -> RunIndex<'_> {
        let grid = self
            .runs
            .get_or_init(|| Arc::new(RunIndex::grid(&self.page)))
            .clone();
        RunIndex::with_grid(&self.page, grid)
    }

    /// The page's pieces of connected linework.
    pub fn clusters(&self) -> Arc<Vec<Cluster>> {
        self.clusters
            .get_or_init(|| Arc::new(clusters(&self.page)))
            .clone()
    }
}

impl Deref for ToolPage {
    type Target = Page;

    fn deref(&self) -> &Page {
        &self.page
    }
}

impl App {
    /// Keep a page read for a tool, for the next call.
    fn ai_keep(&mut self, source: (PathBuf, usize), page: ToolPage) {
        self.ai.pages.retain(|p| p.0 != source);
        self.ai.pages.push_front((source, page));
        self.ai.pages.truncate(PAGE_CACHE);
    }
}

/// Read a sheet's page (on another thread unless it is in memory), do `work` with it there,
/// and come back to the window's thread with the result for `then` to answer the call.
pub(crate) fn with_page<R: Send + 'static>(
    app: &mut App,
    call: Call,
    sheet: u64,
    work: impl FnOnce(&ToolPage) -> Result<R, String> + Send + 'static,
    then: impl FnOnce(&mut App, R, Call) + Send + 'static,
) {
    let Some(source) = app.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) else {
        call.answer(Reply::fail(format!(
            "There is no sheet with id {sheet}. get_takeoff lists the sheets."
        )));
        return;
    };
    // A page kept from an earlier call has its indexes with it; else the window's own.
    let cached = app
        .ai
        .pages
        .iter()
        .find(|p| p.0 == source)
        .map(|p| p.1.clone())
        .or_else(|| {
            let loaded = app.pages.get(&sheet).filter(|l| l.source == source);
            loaded.map(ToolPage::of)
        });
    let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
    std::thread::spawn(move || {
        let done = catch_unwind(AssertUnwindSafe(|| {
            let page = match cached {
                Some(page) => page,
                None => ToolPage::new(Arc::new(
                    takeoff::open(&source.0)
                        .and_then(|doc| takeoff::extract_page(&doc, source.1))
                        .map_err(|e| format!("The sheet could not be read: {e}"))?,
                )),
            };
            let result = work(&page)?;
            Ok::<_, String>((page, result))
        }))
        .unwrap_or_else(|_| Err("The tool stopped unexpectedly on this sheet.".to_string()));
        let _ = tx.send(Msg::Ai(Box::new(move |app: &mut App| match done {
            Ok((page, result)) => {
                app.ai_keep(source, page);
                then(app, result, call);
            }
            Err(e) => call.answer(Reply::fail(e)),
        })));
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
}

/// Carry out a tool call. It is answered now, or when its work is done.
pub(crate) fn call(app: &mut App, call: Call) {
    let args = call.args.clone();
    let args = Args(&args);
    let name = call.name.clone();
    let started = match name.as_str() {
        "get_takeoff" => answered(call, get_takeoff(app)),
        "sheet_info" => sheet_info(app, &args, call),
        "view_sheet" => view_sheet(app, &args, call),
        "sheet_text" => sheet_text(app, &args, call),
        "find_lines" => find_lines(app, &args, call),
        "find_symbols" => find_symbols(app, call),
        "add_symbols" => answered(call, add_symbols(app, &args)),
        "count_symbol" => count_symbol(app, &args, call),
        "count_text" => count_text(app, &args, call),
        "trace_run" => trace_run(app, &args, call),
        "measure_run" => measure_run(app, &args, call),
        "calibrate" => calibrate(app, &args, call),
        "set_scale" => answered(call, simple(set_scale(app, &args))),
        "add_region" => answered(call, simple(add_region(app, &args))),
        "remove_region" => answered(call, simple(remove_region(app, &args))),
        "remove_item" => answered(call, simple(remove_item(app, &args))),
        "show_sheet" => answered(call, simple(show_sheet(app, &args))),
        _ => crate::ai_read::call(app, &args, call),
    };
    // A call whose arguments could not be read was handed back to be told so.
    if let Err(refused) = started {
        let (call, problem) = *refused;
        call.answer(Reply::fail(problem));
    }
}

/// How a tool that works in the background starts: it took the call, or hands it back with
/// what is wrong with its arguments.
pub(crate) type Started = Result<(), Box<(Call, String)>>;

/// Read arguments, handing the call back if one is wrong.
macro_rules! arg {
    ($call:ident, $e:expr) => {
        match $e {
            Ok(v) => v,
            Err(problem) => return Err(Box::new(($call, problem))),
        }
    };
}

pub(crate) use arg;

/// Answer a call at once.
pub(crate) fn answered(call: Call, reply: Reply) -> Started {
    call.answer(reply);
    Ok(())
}

pub(crate) fn simple(result: Result<String, String>) -> Reply {
    match result {
        Ok(text) => Reply::text(text),
        Err(text) => Reply::fail(text),
    }
}

// ---- looking ----

pub(crate) fn get_takeoff(app: &mut App) -> Reply {
    let totals = app.totals();
    let summary = &totals.summary;
    let job = &app.job;
    let sheets: Vec<Value> = job
        .sheets
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "file": s.file.file_name().map(|f| f.to_string_lossy().into_owned()),
                "page": s.page + 1,
                "scale": s.scale.as_ref().map(|sc| sc.label()),
                "zone": s.zone,
            })
        })
        .collect();
    let items: Vec<Value> = job
        .items
        .iter()
        .map(|i| {
            let mut item = json!({
                "id": i.id,
                "name": i.name,
                "kind": i.what(),
                "group": i.group,
                "code": i.code,
                "color": format!("#{:02x}{:02x}{:02x}", i.color[0], i.color[1], i.color[2]),
                "hidden": i.hidden,
            });
            match i.what() {
                Kind::Count => {
                    let rows: Vec<Value> = summary
                        .counts
                        .iter()
                        .filter(|r| r.item == i.id && (r.total > 0 || r.outside > 0))
                        .map(|r| json!({"sheet": r.sheet, "count": r.total, "left_out_by_regions": r.outside}))
                        .collect();
                    item["total"] = json!(totals.count_total(i.id));
                    item["by_sheet"] = json!(rows);
                    item["counts"] = json!(match i.count() {
                        Some(c) if c.symbol.is_some() => "a symbol",
                        Some(c) if c.text.is_some() => "text",
                        _ => "marks added by hand",
                    });
                }
                Kind::Length => {
                    let rows: Vec<Value> = summary
                        .lengths
                        .iter()
                        .filter(|r| r.item == i.id)
                        .map(|r| json!({"sheet": r.sheet, "runs": r.runs, "points": r1(r.points), "length": r.length.map(r1)}))
                        .collect();
                    let (total, unscaled) = totals.length_total(i.id);
                    item["total"] = json!(r1(total));
                    item["sheets_without_a_scale"] = json!(unscaled);
                    if let Some(l) = i.length().filter(|l| l.has_extras()) {
                        item["length_to_order"] = json!(r1(summary.order_total(i.id)));
                        item["order"] = json!({
                            "multiplier": l.multiplier,
                            "waste_percent": l.waste,
                            "drop": l.drop.as_ref().map(|d| d.text.clone()),
                            "drops_per_run": l.drops_per_run,
                            "one_drop_per_counted": l.drop_for,
                        });
                    }
                    item["by_sheet"] = json!(rows);
                    item["runs"] = json!(i.length().map_or(Vec::new(), |l| l
                        .runs
                        .iter()
                        .map(|r| json!({"run": r.id, "sheet": r.sheet, "points": r1(r.length()), "name": r.name}))
                        .collect::<Vec<_>>()));
                }
                Kind::Area | Kind::Volume => {
                    let rows: Vec<Value> = summary
                        .areas
                        .iter()
                        .filter(|r| r.item == i.id)
                        .map(|r| json!({"sheet": r.sheet, "shapes": r.shapes, "quantity": r.quantity}))
                        .collect();
                    let (total, unscaled) = totals.area_total(i.id);
                    item["total"] = json!(r1(total));
                    item["sheets_without_a_scale"] = json!(unscaled);
                    item["by_sheet"] = json!(rows);
                    item["shapes"] = json!(
                        i.shapes()
                            .unwrap_or_default()
                            .iter()
                            .map(|sh| json!({
                                "shape": sh.id,
                                "sheet": sh.sheet,
                                "box": rc(sh.outline.bounds()),
                                "cut_outs": sh.holes.len(),
                                "depth": sh.depth.as_ref().map(|d| d.text.clone()),
                                "name": sh.name,
                            }))
                            .collect::<Vec<_>>()
                    );
                }
            }
            item
        })
        .collect();
    let regions: Vec<Value> = job
        .regions
        .iter()
        .map(|r| {
            let (kind, name) = match &r.kind {
                RegionKind::Exclude => ("exclude", None),
                RegionKind::Only => ("only", None),
                RegionKind::Zone { name } => ("zone", Some(name.clone())),
            };
            json!({"id": r.id, "sheet": r.sheet, "kind": kind, "name": name, "rect": rc(r.rect)})
        })
        .collect();
    if sheets.is_empty() {
        return Reply::text(
            "The takeoff has no drawings yet. Ask the user to add them in StubUp with Add drawings.",
        );
    }
    Reply::text(
        json!({
            "lengths_are_in": job.unit.name(),
            "saved_as": app.job_path,
            "unsaved_changes": app.dirty,
            "sheet_on_screen": app.current,
            "sheets": sheets,
            "items": items,
            "regions": regions,
        })
        .to_string(),
    )
}

pub(crate) fn sheet_info(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let unit = app.job.unit;
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let styles: Vec<Value> = style_totals(page)
                .iter()
                .take(30)
                .filter_map(|t| {
                    let style = page.styles.get(t.style)?;
                    Some(json!({
                        "style": style.label(),
                        "lines": t.segments,
                        "length_pt": t.length.round(),
                        "faint_background": style.faint(),
                    }))
                })
                .collect();
            Ok(json!({
                "width": r1(page.width),
                "height": r1(page.height),
                "made_of": format!("{:?}", page.kind()).to_lowercase(),
                "line_segments": page.segments.len(),
                "lines_of_text": page.texts.len(),
                "scales_written_on_it": takeoff::text::scale_notes(page, unit),
                "layers": page.layers,
                "line_styles_by_length": styles,
            }))
        },
        move |app, mut info, call| {
            if let Some(s) = app.job.sheet(sheet) {
                info["name"] = json!(s.name);
                info["scale_set"] = json!(s.scale.as_ref().map(|sc| sc.label()));
                info["zone"] = json!(s.zone);
            }
            call.answer(Reply::text(info.to_string()));
        },
    );
    Ok(())
}

/// What is drawn over a sheet's picture.
enum Overlay {
    Box(Rect, [u8; 3], i64),
    Path(Vec<Point>, [u8; 3]),
}

/// The takeoff on a sheet, as things to draw.
fn overlay(job: &Job, sheet: u64) -> Vec<Overlay> {
    let mut out = Vec::new();
    for item in job.items.iter().filter(|i| !i.hidden) {
        if let Some(count) = item.count() {
            for mark in count.marks.iter().filter(|m| m.sheet == sheet) {
                if job.counts(mark) {
                    out.push(Overlay::Box(job.mark_box(item.id, mark), item.color, 2));
                }
            }
        }
        if let Some(length) = item.length() {
            for run in length.runs.iter().filter(|r| r.sheet == sheet) {
                for path in &run.paths {
                    out.push(Overlay::Path(path.clone(), item.color));
                }
            }
        }
        for shape in item.shapes().unwrap_or_default() {
            if shape.sheet != sheet {
                continue;
            }
            match &shape.outline {
                Outline::Polygon { points } => {
                    let mut closed = points.clone();
                    closed.extend(points.first().copied());
                    out.push(Overlay::Path(closed, item.color));
                }
                other => out.push(Overlay::Box(other.bounds(), item.color, 2)),
            }
        }
    }
    for region in job.regions.iter().filter(|r| r.sheet == sheet) {
        let color = match region.kind {
            RegionKind::Exclude => [215, 40, 40],
            RegionKind::Only => [30, 150, 60],
            RegionKind::Zone { .. } => [40, 90, 210],
        };
        out.push(Overlay::Box(region.rect, color, 4));
    }
    out
}

pub(crate) fn view_sheet(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let wanted = arg!(call, args.maybe_rect("rect"));
    let (grid, takeoff) = (args.flag("grid", true), args.flag("takeoff", true));
    let Some((file, index)) = app.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) else {
        return Err(Box::new((
            call,
            format!("There is no sheet with id {sheet}."),
        )));
    };
    let bytes = arg!(call, app.doc(&file).map(|d| d.bytes.clone()));
    let drawn = if takeoff {
        overlay(&app.job, sheet)
    } else {
        Vec::new()
    };
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let whole = [0.0, 0.0, page.width, page.height];
            let rect = match wanted {
                Some(r) => [
                    r[0].max(0.0),
                    r[1].max(0.0),
                    r[2].min(page.width),
                    r[3].min(page.height),
                ],
                None => whole,
            };
            let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
            if w < 1.0 || h < 1.0 {
                return Err(format!(
                    "That rectangle is not on the sheet, which is {:.0} × {:.0} points.",
                    page.width, page.height
                ));
            }
            // About 1400 pixels on the longer side, and no finer than 10 pixels a point.
            let scale = (1400.0 / w.max(h)).min(10.0);
            let tile = wanted.map(|_| Tile {
                x: (rect[0] * scale).floor() as u32,
                y: (rect[1] * scale).floor() as u32,
                w: (w * scale).ceil() as u32,
                h: (h * scale).ceil() as u32,
            });
            let rendered =
                PageRenderer::new(bytes, RenderConfig::default()).render(RenderRequest {
                    page: index,
                    kind: RequestKind::Pixels,
                    tile,
                    scale: scale as f32,
                    tag: 0,
                });
            if let Some(e) = rendered.error {
                return Err(format!("The sheet could not be drawn: {e}"));
            }
            let (pw, ph) = (rendered.width as usize, rendered.height as usize);
            let mut picture = Picture::from_rgba(pw, ph, &rendered.rgba)
                .ok_or("The sheet could not be drawn.")?;
            // Where the picture's corner is on the sheet: a tile starts on a whole pixel.
            let origin = tile.map_or([0.0, 0.0], |t| {
                [f64::from(t.x) / scale, f64::from(t.y) / scale]
            });
            let px = |p: Point| [(p[0] - origin[0]) * scale, (p[1] - origin[1]) * scale];
            let step = grid_step(w.max(h));
            let ticks = |from: f64, to: f64| {
                let first = (from / step).ceil() as i64;
                let last = (to / step).floor() as i64;
                (first..=last).map(move |i| i as f64 * step)
            };
            const GRID: [u8; 3] = [0, 120, 255];
            if grid {
                for x in ticks(rect[0], rect[2]) {
                    let at = px([x, 0.0])[0];
                    picture.line([at, 0.0], [at, ph as f64], GRID, 1, 70);
                }
                for y in ticks(rect[1], rect[3]) {
                    let at = px([0.0, y])[1];
                    picture.line([0.0, at], [pw as f64, at], GRID, 1, 70);
                }
            }
            for shape in &drawn {
                match shape {
                    Overlay::Box(r, color, thick) => {
                        let (a, b) = (px([r[0], r[1]]), px([r[2], r[3]]));
                        picture.outline([a[0], a[1], b[0], b[1]], *color, *thick);
                    }
                    Overlay::Path(points, color) => {
                        for pair in points.windows(2) {
                            picture.line(px(pair[0]), px(pair[1]), *color, 3, 200);
                        }
                    }
                }
            }
            if grid {
                for x in ticks(rect[0], rect[2]) {
                    let at = px([x, 0.0])[0] as i64;
                    picture.number(at + 3, 3, &format!("{x:.0}"), 2, GRID);
                }
                for y in ticks(rect[1], rect[3]) {
                    let at = px([0.0, y])[1] as i64;
                    picture.number(3, at + 3, &format!("{y:.0}"), 2, GRID);
                }
            }
            let shown = [
                origin[0],
                origin[1],
                origin[0] + pw as f64 / scale,
                origin[1] + ph as f64 / scale,
            ];
            let note = format!(
                "This picture is {pw} × {ph} pixels and shows the rectangle {} of the sheet, in points; the whole sheet is {:.0} × {:.0}. A pixel (px, py) is the point ({:.1} + px / {scale:.3}, {:.1} + py / {scale:.3}).{}",
                rc(shown),
                page.width,
                page.height,
                shown[0],
                shown[1],
                if grid {
                    format!(
                        " Blue grid lines are every {step:.0} points, numbered at the top and left."
                    )
                } else {
                    String::new()
                }
            );
            Ok((picture.png()?, note))
        },
        |_, (png, note), call| call.answer(Reply::picture(&png, note)),
    );
    Ok(())
}

pub(crate) fn sheet_text(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let within = arg!(call, args.maybe_rect("rect"));
    let needle = args.text("contains").ok().map(|s| s.to_lowercase());
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let found: Vec<&takeoff::text::Text> = page
                .texts
                .iter()
                .filter(|t| {
                    within.is_none_or(|r| {
                        inside(
                            [(t.rect[0] + t.rect[2]) / 2.0, (t.rect[1] + t.rect[3]) / 2.0],
                            r,
                        )
                    })
                })
                .filter(|t| {
                    needle
                        .as_ref()
                        .is_none_or(|n| t.text.to_lowercase().contains(n))
                })
                .collect();
            if found.is_empty() {
                return Ok(if page.texts.is_empty() {
                    "This sheet has no text that can be read: its lettering is drawn as linework, or it is a scan. Look at it with view_sheet instead.".to_string()
                } else {
                    "No text matches.".to_string()
                });
            }
            let mut out = format!(
                "{} of text, each with its box [x0, y0, x1, y1]:\n",
                count(found.len(), "line")
            );
            for t in found.iter().take(LIST_LIMIT) {
                out.push_str(&format!("{} {}\n", rc(t.rect), t.text));
            }
            if found.len() > LIST_LIMIT {
                out.push_str(&format!(
                    "… and {} more. Narrow it with `rect` or `contains`.\n",
                    found.len() - LIST_LIMIT
                ));
            }
            Ok(out)
        },
        |_, text, call| call.answer(Reply::text(text)),
    );
    Ok(())
}

/// A straight line put together from the pieces drawn along it.
struct Long {
    a: Point,
    b: Point,
    pieces: usize,
    style: u32,
}

/// The straight stroked lines on a page at least `min` long, with pieces along one line that
/// are no more than `gap` apart joined (the dashes of a match line), longest first.
fn long_lines(page: &Page, within: Option<Rect>, min: f64, gap: f64) -> Vec<Long> {
    // Pieces on one infinite line share a direction and a distance from the origin.
    type Piece = (f64, f64, u32);
    let mut groups: HashMap<(i64, i64), (Point, Vec<Piece>)> = HashMap::new();
    for s in &page.segments {
        if s.curve || !page.style(s).is_some_and(|st| st.stroked()) {
            continue;
        }
        if within.is_some_and(|r| !(inside(s.a, r) && inside(s.b, r))) {
            continue;
        }
        let (mut dx, mut dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        let len = dx.hypot(dy);
        if !len.is_finite() || len < 0.5 {
            continue;
        }
        // One direction for both ways a line can be drawn, with vertical pointing down.
        if dx < -1e-9 || (dx.abs() <= 1e-9 && dy < 0.0) {
            (dx, dy) = (-dx, -dy);
        }
        let (mut ux, mut uy) = (dx / len, dy / len);
        if uy.atan2(ux) <= -std::f64::consts::FRAC_PI_2 + 1e-4 {
            (ux, uy) = (-ux, -uy);
        }
        let angle = uy.atan2(ux);
        let offset = s.a[0] * uy - s.a[1] * ux;
        let key = (
            (angle * 2000.0).round() as i64,
            (offset * 2.0).round() as i64,
        );
        let group = groups.entry(key).or_insert(([ux, uy], Vec::new()));
        let along = |p: Point| p[0] * group.0[0] + p[1] * group.0[1];
        let (t0, t1) = (along(s.a), along(s.b));
        group.1.push((t0.min(t1), t0.max(t1), s.style));
    }
    let mut out = Vec::new();
    for ((_, offset2), (u, mut pieces)) in groups {
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The line's distance from the origin, to turn a position along it back into a point.
        let offset = offset2 as f64 / 2.0;
        let at = |t: f64| [t * u[0] + offset * u[1], t * u[1] - offset * u[0]];
        let mut run: Option<(f64, f64, usize, u32)> = None;
        let mut flush = |run: Option<(f64, f64, usize, u32)>| {
            if let Some((t0, t1, n, style)) = run
                && t1 - t0 >= min
            {
                out.push(Long {
                    a: at(t0),
                    b: at(t1),
                    pieces: n,
                    style,
                });
            }
        };
        for (t0, t1, style) in pieces {
            run = match run {
                Some((r0, r1, n, st)) if t0 - r1 <= gap => Some((r0, r1.max(t1), n + 1, st)),
                other => {
                    flush(other);
                    Some((t0, t1, 1, style))
                }
            };
        }
        flush(run);
    }
    out.sort_by(|a, b| {
        let len = |l: &Long| (l.b[0] - l.a[0]).hypot(l.b[1] - l.a[1]);
        len(b).total_cmp(&len(a))
    });
    out
}

pub(crate) fn find_lines(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let within = arg!(call, args.maybe_rect("rect"));
    let min = args.number("min_length");
    let gap = args.number("gap").unwrap_or(6.0).clamp(0.0, 200.0);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let min = min.unwrap_or(page.width.min(page.height) / 5.0).max(2.0);
            let found = long_lines(page, within, min, gap);
            if found.is_empty() {
                return Ok(format!(
                    "No straight line of {min:.0} points or more{}. Try a smaller min_length; a scan has no lines at all.",
                    if within.is_some() { " in that box" } else { "" }
                ));
            }
            let mut out = format!(
                "{} of {min:.0} points or more on a sheet of {:.0} × {:.0}, longest first:\n",
                count(found.len(), "line"),
                page.width,
                page.height
            );
            for l in found.iter().take(LIST_LIMIT) {
                let (dx, dy) = ((l.b[0] - l.a[0]).abs(), (l.b[1] - l.a[1]).abs());
                let dir = if dy <= 0.5 {
                    "horizontal"
                } else if dx <= 0.5 {
                    "vertical"
                } else {
                    "angled"
                };
                let style = page
                    .styles
                    .get(l.style as usize)
                    .map_or(String::new(), |s| s.label());
                out.push_str(&format!(
                    "{} to {} {dir}, {:.0} long, {style}{}\n",
                    pt(l.a),
                    pt(l.b),
                    dx.hypot(dy),
                    if l.pieces > 1 {
                        format!(", in {} pieces", l.pieces)
                    } else {
                        String::new()
                    }
                ));
            }
            if found.len() > LIST_LIMIT {
                out.push_str(&format!(
                    "… and {} shorter ones. Raise min_length or give a rect.\n",
                    found.len() - LIST_LIMIT
                ));
            }
            Ok(out)
        },
        |_, text, call| call.answer(Reply::text(text)),
    );
    Ok(())
}

// ---- symbols ----

/// A picture of found symbols, each in a cell with its number.
pub(crate) fn contact_sheet(list: &[FoundSymbol]) -> Result<Vec<u8>, String> {
    const CELL: usize = 150;
    let columns = (list.len() as f64).sqrt().ceil().clamp(1.0, 8.0) as usize;
    let rows = list.len().div_ceil(columns).max(1);
    let mut picture = Picture::blank(columns * CELL + 1, rows * CELL + 1);
    for (i, found) in list.iter().enumerate() {
        let (x, y) = (((i % columns) * CELL) as f64, ((i / columns) * CELL) as f64);
        let cell = CELL as f64;
        picture.outline([x, y, x + cell, y + cell], [200, 200, 200], 1);
        let t = &found.template;
        // Room is left at the top for the number.
        let scale = (110.0 / t.width.max(1e-6))
            .min(100.0 / t.height.max(1e-6))
            .min(14.0);
        let origin = [
            x + (cell - t.width * scale) / 2.0,
            y + 30.0 + (cell - 30.0 - t.height * scale) / 2.0,
        ];
        let px = |p: Point| [origin[0] + p[0] * scale, origin[1] + p[1] * scale];
        for line in &t.segments {
            picture.line(px(line[0]), px(line[1]), [0, 0, 0], 2, 255);
        }
        picture.number(
            x as i64 + 6,
            y as i64 + 6,
            &found.id.to_string(),
            3,
            [215, 40, 40],
        );
    }
    picture.png()
}

pub(crate) fn find_symbols(app: &mut App, call: Call) -> Started {
    if app.job.sheets.is_empty() {
        return Err(Box::new((
            call,
            "The takeoff has no drawings yet.".to_string(),
        )));
    }
    let tasks = app.sheet_tasks();
    let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
    std::thread::spawn(move || {
        let (skipped, left_out, result) = search_symbols(tasks);
        let picture = result
            .as_ref()
            .ok()
            .filter(|list| !list.is_empty())
            .map(|list| contact_sheet(list));
        let _ = tx.send(Msg::Ai(Box::new(move |app: &mut App| {
            let list = match result {
                Ok(list) => list,
                Err(e) => {
                    call.answer(Reply::fail(format!("Couldn't search the sheets: {e}")));
                    return;
                }
            };
            let mut unread = if skipped > 0 {
                format!(
                    " {} could not be read and NOT searched.",
                    count(skipped, "sheet")
                )
            } else {
                String::new()
            };
            if !left_out.is_empty() {
                let ids: Vec<String> = left_out.iter().map(u64::to_string).collect();
                unread.push_str(&format!(
                    " Sheets {} were too large to search together with the rest and were NOT searched for shapes; symbols added with add_symbols are counted on them afterwards.",
                    ids.join(", ")
                ));
            }
            let mut text = format!(
                "{} found.{unread} In the picture each is drawn with its number in red. For each: how many copies, on how many sheets, and one example to look at with view_sheet.\n",
                count(list.len(), "repeated shape")
            );
            for f in &list {
                text.push_str(&format!(
                    "{}: {} on {}; {:.0} × {:.0} pt; example on sheet {} at {}{}\n",
                    f.id,
                    f.count(),
                    count(f.sheets(), "sheet"),
                    f.template.width,
                    f.template.height,
                    f.sheet,
                    rc(f.rect),
                    if f.inside.is_empty() {
                        String::new()
                    } else {
                        format!("; {} more are part of a bigger symbol", f.inside.len())
                    }
                ));
            }
            let reply = match picture {
                Some(Ok(png)) => Reply::picture(&png, text),
                _ if list.is_empty() => Reply::text(format!(
                    "No repeated shapes were found.{unread} Count a symbol from one copy with count_symbol."
                )),
                _ => Reply::text(text),
            };
            app.ai.found = list;
            app.ai.found_left_out = left_out;
            call.answer(reply);
        })));
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
    Ok(())
}

/// The count of an item by sheet, for an answer.
pub(crate) fn count_report(app: &mut App, item: u64) -> Value {
    let totals = app.totals();
    let summary = &totals.summary;
    let rows: Vec<Value> = summary
        .counts
        .iter()
        .filter(|r| r.item == item && (r.total > 0 || r.outside > 0))
        .map(|r| json!({"sheet": r.sheet, "count": r.total, "left_out_by_regions": r.outside}))
        .collect();
    json!({
        "item": item,
        "name": app.job.item(item).map(|i| i.name.clone()),
        "total": totals.count_total(item),
        "by_sheet": rows,
    })
}

pub(crate) fn add_symbols(app: &mut App, args: &Args) -> Reply {
    let wanted: HashMap<usize, String> = args
        .0
        .get("symbols")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let id = usize::try_from(s.get("id")?.as_u64()?).ok()?;
                    Some((id, s.get("name")?.as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    if wanted.is_empty() {
        return Reply::fail("`symbols` must list at least one {id, name}.");
    }
    if let Err(e) = wanted.values().try_for_each(|name| plain("name", name)) {
        return Reply::fail(e);
    }
    let chosen: Vec<FoundSymbol> = app
        .ai
        .found
        .iter()
        .filter(|f| wanted.contains_key(&f.id))
        .cloned()
        .map(|mut f| {
            f.add = true;
            f
        })
        .collect();
    if chosen.is_empty() {
        return Reply::fail(
            "None of those numbers is in the last find_symbols list. Call find_symbols first.",
        );
    }
    let missing = wanted.len() - chosen.len();
    let status = std::mem::take(&mut app.status);
    let left_out = app.ai.found_left_out.clone();
    let items = app.add_found_named(chosen, &wanted, &left_out);
    if items.is_empty() {
        return Reply::fail(std::mem::replace(&mut app.status, status));
    }
    app.status = status;
    let added: Vec<Value> = items.iter().map(|i| count_report(app, *i)).collect();
    Reply::text(format!(
        "Added {}{}: {}",
        count(items.len(), "count item"),
        if missing > 0 {
            format!(
                " ({} not in the list)",
                if missing == 1 {
                    "1 number was".to_string()
                } else {
                    format!("{missing} numbers were")
                }
            )
        } else {
            String::new()
        },
        Value::from(added)
    ))
}

/// Answer a call with an item's count once every sheet has been searched for it.
pub(crate) fn when_counted(app: &mut App, item: u64, call: Call) {
    app.ai.pending.push(Pending {
        ready: Box::new(move |app| !app.counting(item)),
        finish: Box::new(move |app| {
            let mut report = count_report(app, item);
            // The app says so when sheets could not be searched.
            if app.status.contains("NOT") {
                report["warning"] = json!(app.status);
            }
            Reply::text(report.to_string())
        }),
        call,
    });
}

pub(crate) fn count_symbol(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let rect = arg!(call, args.rect("rect"));
    let name = arg!(call, args.name("name"));
    let template_name = name.clone();
    with_page(
        app,
        call,
        sheet,
        move |page| {
            template_from_region(page, rect, &template_name, false).map_err(|e| {
                format!("{e}. The box must hold all of one copy of the symbol's linework.")
            })
        },
        move |app, template, call| {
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
            let item = edited(app, |job| {
                let item = job.add_count(&name);
                job.set_symbol(item, symbol)?;
                Ok(item)
            });
            match item {
                Ok(item) => {
                    app.active = Some(item);
                    show(app, sheet);
                    app.start_count(item);
                    when_counted(app, item, call);
                }
                Err(e) => call.answer(Reply::fail(e)),
            }
        },
    );
    Ok(())
}

pub(crate) fn count_text(app: &mut App, args: &Args, call: Call) -> Started {
    let text = arg!(call, args.name("text"));
    if app.job.sheets.is_empty() {
        return Err(Box::new((
            call,
            "The takeoff has no drawings yet.".to_string(),
        )));
    }
    if !app.count_text(&text, args.flag("whole_word", true)) {
        return Err(Box::new((call, app.status.clone())));
    }
    match app.active {
        Some(item) => when_counted(app, item, call),
        None => return Err(Box::new((call, "The item could not be made.".to_string()))),
    }
    Ok(())
}

// ---- runs ----

/// Add a run to the length item called `name`, making the item if there is none. One undo step.
pub(crate) fn add_run(
    app: &mut App,
    name: &str,
    sheet: u64,
    paths: Vec<Vec<Point>>,
    traced: bool,
) -> Result<(u64, u64), String> {
    let existing = app
        .job
        .items
        .iter()
        .find(|i| i.what() == Kind::Length && i.name.eq_ignore_ascii_case(name))
        .map(|i| i.id);
    let already = existing
        .and_then(|id| app.job.item(id))
        .and_then(|i| i.length())
        .is_some_and(|l| l.runs.iter().any(|r| r.sheet == sheet && r.paths == paths));
    if already {
        return Err(format!("That run is already measured in {name}."));
    }
    let added = edited(app, |job| {
        let item = existing.unwrap_or_else(|| job.add_length(name));
        let run = job.add_run(item, sheet, paths, traced)?;
        Ok((item, run))
    })?;
    app.active = Some(added.0);
    app.set_hidden(added.0, false);
    show(app, sheet);
    Ok(added)
}

pub(crate) fn bounds(paths: &[Vec<Point>]) -> Rect {
    let mut r = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in paths.iter().flatten() {
        r = [
            r[0].min(p[0]),
            r[1].min(p[1]),
            r[2].max(p[0]),
            r[3].max(p[1]),
        ];
    }
    r
}

pub(crate) fn trace_run(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let at = arg!(call, args.point("at"));
    let name = arg!(call, args.name("item"));
    let whole_style = args.flag("whole_style", false);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let index = page.runs();
            let Some(seed) = index.pick(at, 4.0) else {
                let any = page
                    .segments
                    .iter()
                    .any(|s| page.style(s).is_some_and(|st| st.stroked()));
                return Err(if any {
                    "There is no line within 4 points of that point. Take an exact point from find_lines, or zoom in with view_sheet.".to_string()
                } else {
                    "This sheet's lines are drawn as filled shapes or it is a scan: there is nothing to trace. Use measure_run with points along the run.".to_string()
                });
            };
            let style = page
                .segments
                .get(seed)
                .and_then(|s| page.style(s))
                .map_or(String::new(), |s| s.label());
            let ids = if whole_style {
                index.same_style(seed)
            } else {
                index.trace(seed, &TraceOptions::default())
            };
            // Joined into paths the same way as a click with Trace, so the same run traced
            // either way is seen to be already measured.
            let paths = polylines(&lines(page, ids));
            Ok((paths, style))
        },
        move |app, (paths, style), call| {
            let pieces: usize = paths.iter().map(|p| p.len().saturating_sub(1)).sum();
            let (points, around) = (path_length(&paths), bounds(&paths));
            call.answer(simple(add_run(app, &name, sheet, paths, true).map(
                |(item, run)| {
                    json!({
                        "item": item,
                        "run": run,
                        "length": length_text(app, sheet, points),
                        "lines": pieces,
                        "box": rc(around),
                        "line_style": style,
                    })
                    .to_string()
                },
            )));
        },
    );
    Ok(())
}

pub(crate) fn measure_run(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let name = arg!(call, args.name("item"));
    let points: Vec<Point> = args
        .0
        .get("points")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(point_of).collect())
        .unwrap_or_default();
    if points.len() < 2 {
        return Err(Box::new((
            call,
            "`points` must be at least two points: [[x, y], [x, y]].".to_string(),
        )));
    }
    let snap = args.flag("snap", true);
    let radius = args.number("radius").unwrap_or(5.0).clamp(0.0, 50.0);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            if !snap {
                return Ok((points, Vec::new()));
            }
            let snapper = page.snapper();
            let mut kinds = Vec::new();
            let snapped = points
                .iter()
                .map(|p| {
                    let s = snapper.snap(page, *p, radius);
                    kinds.push(match s.kind {
                        SnapKind::End => "line end",
                        SnapKind::Cross => "crossing",
                        SnapKind::Line => "on a line",
                        SnapKind::Free => "NOT on the drawing",
                    });
                    s.point
                })
                .collect();
            Ok((snapped, kinds))
        },
        move |app, (points, kinds), call| {
            let shown: Vec<Value> = points
                .iter()
                .enumerate()
                .map(|(i, p)| json!({"point": pt(*p), "snapped_to": kinds.get(i)}))
                .collect();
            let length = path_length(std::slice::from_ref(&points));
            call.answer(simple(add_run(app, &name, sheet, vec![points], false).map(
                |(item, run)| {
                    json!({
                        "item": item,
                        "run": run,
                        "length": length_text(app, sheet, length),
                        "points": shown,
                    })
                    .to_string()
                },
            )));
        },
    );
    Ok(())
}

// ---- scale ----

/// The scale a sheet has, said as what an inch on it is.
pub(crate) fn scale_said(app: &App, sheet: u64) -> String {
    match app.job.real(sheet, 72.0) {
        Some(v) => format!("1 in on the sheet is {}", fmt_length(v, app.job.unit)),
        None => "no scale".to_string(),
    }
}

pub(crate) fn set_scale(app: &mut App, args: &Args) -> Result<String, String> {
    let text = args.text("scale")?;
    let sheets: Vec<u64> = match args.0.get("sheets").and_then(Value::as_array) {
        Some(list) => list.iter().filter_map(Value::as_u64).collect(),
        None => app.job.sheets.iter().map(|s| s.id).collect(),
    };
    let known: Vec<u64> = sheets
        .iter()
        .copied()
        .filter(|id| app.job.sheet(*id).is_some())
        .collect();
    let Some(first) = known.first().copied() else {
        return Err("None of those is a sheet's id.".to_string());
    };
    edited(app, |job| job.set_scale(&known, &text))?;
    app.scale_text_for = None;
    Ok(format!(
        "Scale {text} set on {}: {}.",
        count(known.len(), "sheet"),
        scale_said(app, first)
    ))
}

pub(crate) fn calibrate(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let (a, b) = (arg!(call, args.point("a")), arg!(call, args.point("b")));
    let length = arg!(call, args.text("length"));
    let scope = args
        .text("apply_to")
        .unwrap_or_else(|_| "sheet".to_string());
    let snap = args.flag("snap", true);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            if !snap {
                return Ok((a, b));
            }
            let snapper = page.snapper();
            Ok((
                snapper.snap(page, a, 4.0).point,
                snapper.snap(page, b, 4.0).point,
            ))
        },
        move |app, (a, b), call| {
            let file = app.job.sheet(sheet).map(|s| s.file.clone());
            let sheets: Vec<u64> = app
                .job
                .sheets
                .iter()
                .filter(|s| match scope.as_str() {
                    "all" => true,
                    "file" => Some(&s.file) == file.as_ref(),
                    _ => s.id == sheet,
                })
                .map(|s| s.id)
                .collect();
            let done = edited(app, |job| job.calibrate(&sheets, a, b, &length)).map(|()| {
                app.scale_text_for = None;
                show(app, sheet);
                format!(
                    "Calibrated {} from {} to {} = {length}: {}.",
                    count(sheets.len(), "sheet"),
                    pt(a),
                    pt(b),
                    scale_said(app, sheet)
                )
            });
            call.answer(simple(done));
        },
    );
    Ok(())
}

// ---- regions and items ----

pub(crate) fn add_region(app: &mut App, args: &Args) -> Result<String, String> {
    let sheet = args.id("sheet")?;
    let rect = args.rect("rect")?;
    let kind = match args.text("kind")?.as_str() {
        "exclude" => RegionKind::Exclude,
        "only" => RegionKind::Only,
        "zone" if args.text("name").is_err() => return Err("A zone needs a `name`.".to_string()),
        "zone" => RegionKind::Zone {
            name: args.name("name")?,
        },
        other => return Err(format!("`kind` is exclude, only or zone, not {other}.")),
    };
    let total = |app: &mut App| app.summary().counts.iter().map(|r| r.total).sum::<usize>();
    let before = total(app);
    let id = edited(app, |job| job.add_region(sheet, rect, kind))?;
    show(app, sheet);
    let after = total(app);
    Ok(format!(
        "Region {id} added on {}. Counted symbols and tags went from {before} to {after}.",
        sheet_name(app, sheet)
    ))
}

pub(crate) fn remove_region(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("region")?;
    if !app.job.regions.iter().any(|r| r.id == id) {
        return Err(format!("There is no region {id}."));
    }
    edited(app, |job| {
        job.remove_region(id);
        Ok(())
    })?;
    app.selected_region = None;
    Ok("Region removed.".to_string())
}

pub(crate) fn remove_item(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("item")?;
    let Some(name) = app.job.item(id).map(|i| i.name.clone()) else {
        return Err(format!("There is no item {id}."));
    };
    let status = std::mem::take(&mut app.status);
    app.remove_item(id);
    app.status = status;
    Ok(format!("{name} removed."))
}

pub(crate) fn show_sheet(app: &mut App, args: &Args) -> Result<String, String> {
    let sheet = args.id("sheet")?;
    if app.job.sheet(sheet).is_none() {
        return Err(format!("There is no sheet with id {sheet}."));
    }
    if app.drawing() {
        return Err(
            "The user is in the middle of drawing on another sheet; it was not changed."
                .to_string(),
        );
    }
    app.show_sheet(sheet);
    Ok(format!("{} is on screen.", sheet_name(app, sheet)))
}
