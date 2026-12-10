//! The rest of what the app does, as tools for the assistant: files and exports, sheets, counting
//! by hand, an item's settings, areas and volumes, and revisions. With [`crate::ai_tools`] this
//! is everything a user can do to a takeoff from the window.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};
use takeoff::{
    Document, Page, Point,
    columns::{Duplicate, GridLine, Gridded, columns, duplicates},
    job::{Depth, ItemKind, Job, Kind, Mark, Outline},
    scale::Unit,
    snap::Snapper,
    symbol::Rotation,
};

use crate::{
    App, Msg, SheetTask, TAG_LIMIT,
    ai::{Call, Pending, Reply},
    ai_tools::{
        Args, Started, answered, arg, edited, plain, point_of, pt, r1, rc, show, simple, tool,
        when_counted, with_page,
    },
    count,
};

/// The most marks or changes one answer lists.
const LIST_LIMIT: usize = 400;

pub fn definitions() -> Vec<Value> {
    let sheet = json!({"type": "integer", "description": "A sheet's id, from get_takeoff"});
    let item = json!({"type": "integer", "description": "An item's id, from get_takeoff"});
    let path =
        |what: &str| json!({"type": "string", "description": format!("{what}. An absolute path.")});
    let point = |what: &str| {
        json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2,
            "description": format!("{what}, as [x, y] in points")})
    };
    let points = |what: &str| {
        json!({"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "description": format!("{what}, each [x, y] in points")})
    };
    let shape = json!({
        "polygon": points("The corners of a polygon, in order (at least three)"),
        "rect": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
            "description": "A rectangle, as [x0, y0, x1, y1] in points"},
        "circle": {"type": "object", "description": "A circle",
            "properties": {"center": point("Its centre"), "radius": {"type": "number", "description": "In points"}},
            "required": ["center", "radius"]},
    });
    let with_shape = |mut properties: Value| {
        if let (Some(p), Some(s)) = (properties.as_object_mut(), shape.as_object()) {
            p.extend(s.clone());
        }
        properties
    };
    vec![
        // ---- quantities and files ----
        tool(
            "quantities",
            "The takeoff's quantities as CSV, the same as Export CSV writes: every item by sheet with totals, lengths to order with how they were worked out, named measurements, and quantities by zone. Where items are in groups each table has a `group` column first: read the tables by their headings. This is what an estimate is priced from. Sheets without a scale are left out of length and area totals and noted.",
            json!({}),
            &[],
        ),
        tool(
            "export_csv",
            "Write the quantities to a CSV file, for a spreadsheet.",
            json!({"path": path("The file to write")}),
            &["path"],
        ),
        tool(
            "export_accubid",
            "Write the quantities as a flat CSV for Accubid to import: one row per item, or per item and zone, with the columns Item, Qty, Unit, Part, Location, Group, Note. Qty is what is bought (a length to order where the item has conductors, drops or waste). Part is the item's `code`: set it with update_item so rows match the user's Accubid database. Accubid has no fixed layout; its import asks which column is which.",
            json!({"path": path("The file to write")}),
            &["path"],
        ),
        tool(
            "export_marked_pdf",
            "Write a copy of each drawing into a folder, named <drawing>-takeoff.pdf, with every counted symbol boxed, every run and area drawn in its item's colour, and a legend of the quantities. The original drawings are not changed. Hidden items are in the legend but not drawn.",
            json!({"folder": path("The folder to write into; it is made if it is not there")}),
            &["folder"],
        ),
        tool(
            "save_takeoff",
            "Save the takeoff as a .json file StubUp can open again. Without `path` it is saved where it was last saved or opened.",
            json!({"path": path("The file to write")}),
            &[],
        ),
        tool(
            "open_takeoff",
            "Open a saved takeoff (.json) in place of the one that is open. Refused while there are unsaved changes: save them with save_takeoff first, or ask the user to decide in StubUp's window.",
            json!({"path": path("The takeoff to open")}),
            &["path"],
        ),
        tool(
            "add_drawings",
            "Add PDF drawings to the takeoff: every page of each becomes a sheet, and the symbols and tags already being counted are looked for on them.",
            json!({"files": {"type": "array", "items": {"type": "string"}, "description": "PDF files, as absolute paths"}}),
            &["files"],
        ),
        tool(
            "undo",
            "Undo the last change to the takeoff, as Ctrl+Z does, whoever made it.",
            json!({}),
            &[],
        ),
        tool("redo", "Redo what was last undone.", json!({}), &[]),
        tool(
            "set_unit",
            "Choose the unit lengths are reported in: ft, in, m or mm. Areas and volumes are in its square and cube.",
            json!({"unit": {"type": "string", "enum": ["ft", "in", "m", "mm"]}}),
            &["unit"],
        ),
        // ---- sheets ----
        tool(
            "rename_sheet",
            "Rename a sheet, for example to its drawing number. The name is used in the quantities.",
            json!({"sheet": sheet, "name": {"type": "string"}}),
            &["sheet", "name"],
        ),
        tool(
            "read_sheet_numbers",
            "Read each sheet's number (E-101, A3.01) from its title block. A guess from the lettering at the edge of the sheet, for you to check before renaming sheets with rename_sheet.",
            json!({}),
            &[],
        ),
        tool(
            "set_sheet_zone",
            "Put a whole sheet in a zone (a floor, a building, a phase), or in none with an empty name. Quantities are then also reported by zone. For part of a sheet use add_region with kind 'zone'.",
            json!({"sheet": sheet, "zone": {"type": "string"}}),
            &["sheet", "zone"],
        ),
        tool(
            "remove_sheet",
            "Take a sheet out of the takeoff, with everything counted and measured on it.",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
        tool(
            "find_drawn_twice",
            "Find the parts of sheets that an earlier sheet also shows, from the column grid bubbles the sheets share: where two plans meet, what is in the shared bay would be counted on both. Each is offered as a box on the later sheet with how many counted symbols are in it; leave one out with add_region kind 'exclude'. Sheets with exactly the same grid are usually another floor or trade, not a repeat.",
            json!({}),
            &[],
        ),
        tool(
            "replace_with_revision",
            "Show a revised drawing in place of a sheet's. Everything taken off the sheet stays; symbols and text are counted again on the new drawing. Answers when the recount is done.",
            json!({
                "sheet": sheet,
                "file": path("The revised PDF"),
                "page": {"type": "integer", "description": "The page of that PDF, from 1 (default: the same page number the sheet has now)"},
                "all_sheets_of_the_pdf": {"type": "boolean", "description": "Replace every sheet that came from the same old PDF, page for page (default false)"},
            }),
            &["sheet", "file"],
        ),
        tool(
            "revision_changes",
            "What changed on a sheet that was replaced with a revision: a box around each place where linework or text was added or removed, and how many of the marks and measurements lie in one. Compared by position.",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
        // ---- items ----
        tool(
            "new_item",
            "Add an empty takeoff item: a count to mark by hand with add_marks, or a length, area or volume to measure into.",
            json!({"kind": {"type": "string", "enum": ["count", "length", "area", "volume"]}, "name": {"type": "string"}}),
            &["kind", "name"],
        ),
        tool(
            "update_item",
            "Change an item's name, the group it is listed under, its colour on the sheets, or whether it is hidden. A hidden item is still counted and exported, but not drawn. Groups (Lighting, Power, Fire alarm) only lay out the list in StubUp; quantities are the same.",
            json!({
                "item": item,
                "name": {"type": "string"},
                "group": {"type": "string", "description": "The group to list it under; empty for none"},
                "code": {"type": "string", "description": "Its code in the user's estimating database (part or item number), written to the Part column of the Accubid export; empty for none. Only use a code the user gave you or that is in their files."},
                "color": {"type": "string", "description": "As #rrggbb"},
                "hidden": {"type": "boolean"},
            }),
            &["item"],
        ),
        // ---- counting by hand ----
        tool(
            "list_marks",
            "The marks of a count item: where each is, whether the matcher found it or it was added by hand, and whether it is counted, was removed by hand, or is left out by a region.",
            json!({"item": item, "sheet": sheet}),
            &["item"],
        ),
        tool(
            "add_marks",
            "Count by hand: add a mark to a count item at each point, as a click with Add / remove does. A point on a found symbol that was removed puts it back; a point where one is already counted adds nothing. Marks added by hand always count, whatever regions say. One undo step.",
            json!({"item": item, "sheet": sheet, "points": points("Where to add marks: the middle of each symbol")}),
            &["item", "sheet", "points"],
        ),
        tool(
            "remove_marks",
            "Take marks out of a count, by their ids (from list_marks) or by points on them. A found symbol stays remembered as removed, so counting again does not bring it back. One undo step.",
            json!({
                "item": item,
                "marks": {"type": "array", "items": {"type": "integer"}, "description": "Mark ids"},
                "sheet": sheet,
                "points": points("Points on the marks to remove, on `sheet`"),
            }),
            &["item"],
        ),
        tool(
            "move_mark",
            "Move a counted mark to another place.",
            json!({"item": item, "mark": {"type": "integer"}, "to": point("Where to")}),
            &["item", "mark", "to"],
        ),
        tool(
            "set_symbol_options",
            "Change how a count item's symbol is matched, and count it again. Raise `tolerance` if copies are missed, lower it if look-alikes are counted. Answers with the new count.",
            json!({
                "item": item,
                "tolerance": {"type": "number", "description": "How far a copy's lines may be from the symbol's, 0.1 to 3 points (0.6 to start)"},
                "min_score": {"type": "number", "description": "How much of the symbol must be there, 0.5 to 1 (0.9 to start)"},
                "rotation": {"type": "string", "enum": ["any", "right_angles", "none"], "description": "Copies may be turned any way, by 90 degrees only, or must be upright"},
                "mirror": {"type": "boolean", "description": "Also count mirror images"},
                "max_clutter": {"type": ["number", "null"], "description": "Skip copies with more than this much other linework inside, as a fraction of the symbol's own (0.25 is usual): a plain receptacle is then not counted where a GFCI one is drawn. null turns it off"},
                "strokes_only": {"type": "boolean", "description": "Match against stroked lines only, not filled shapes"},
            }),
            &["item"],
        ),
        tool(
            "count_again",
            "Search every sheet again for a count item's symbol or text. Marks added and removed by hand are kept.",
            json!({"item": item}),
            &["item"],
        ),
        tool(
            "find_tags",
            "Look through every sheet for text that reads as a tag (capitals with a number: LP-1, EF3, P-101A) and list each with how often it is written. A tag with a second line under it is also listed as 'P1 / 4'. Count the ones wanted with count_text.",
            json!({}),
            &[],
        ),
        // ---- lengths ----
        tool(
            "set_length_extras",
            "Turn a length item's measured length into a length to order: how many times the run is pulled, a drop or riser that is not on the plan, and waste. The measured length is still reported beside it.",
            json!({
                "item": item,
                "multiplier": {"type": "number", "description": "How many times the run is pulled, 1 to 500: 3 for three conductors"},
                "waste_percent": {"type": "number", "description": "Added last, 0 to 100"},
                "drop": {"type": "string", "description": "A length not on the plan (8ft, 30in, 2.5m); empty for none"},
                "drops_per_run": {"type": "integer", "description": "Drops added for each measured run, 0 to 20: 2 is one at each end"},
                "one_drop_per_counted": {"type": ["integer", "null"], "description": "A count item each of whose counted symbols adds one more drop; null for none"},
            }),
            &["item"],
        ),
        tool(
            "name_measurement",
            "Give one run or shape a name of its own ('Feeder to MCC-1'); an empty name clears it. Named measurements are shown on the sheet and listed in the quantities.",
            json!({"item": item, "measurement": {"type": "integer", "description": "A run's or a shape's id"}, "name": {"type": "string"}}),
            &["item", "measurement", "name"],
        ),
        tool(
            "remove_measurement",
            "Remove one run from a length item, or one shape from an area or volume item.",
            json!({"item": item, "measurement": {"type": "integer", "description": "A run's or a shape's id"}}),
            &["item", "measurement"],
        ),
        // ---- areas and volumes ----
        tool(
            "add_area",
            "Measure an area, or with `depth` a volume: give one of `polygon`, `rect` or `circle`. It is added to the area (or volume) item named `item`, which is made if there is none. Polygon corners and rectangle corners are snapped to the drawing. Answers with the area and perimeter.",
            with_shape(json!({
                "sheet": sheet,
                "item": {"type": "string", "description": "The item's name: 'Slab on grade'"},
                "depth": {"type": "string", "description": "A height or depth (8ft, 6in, 2.5m) to make it a volume"},
                "snap": {"type": "boolean", "description": "Snap corners to the linework (default true)"},
            })),
            &["sheet", "item"],
        ),
        tool(
            "add_cutout",
            "Take an opening out of a measured area or volume (a column, an island): give one of `polygon`, `rect` or `circle`, wholly inside the shape. Its area is taken off; the perimeter stays the outline's.",
            with_shape(
                json!({"item": item, "shape": {"type": "integer", "description": "The shape's id"}}),
            ),
            &["item", "shape"],
        ),
        tool(
            "clear_cutouts",
            "Put back everything cut out of a shape.",
            json!({"item": item, "shape": {"type": "integer"}}),
            &["item", "shape"],
        ),
    ]
}

/// Carry out one of this module's tools.
pub(crate) fn call(app: &mut App, args: &Args, call: Call) -> Started {
    let name = call.name.clone();
    let now = |call: Call, result: Result<String, String>| answered(call, simple(result));
    match name.as_str() {
        "quantities" => {
            let csv = app.job.csv();
            answered(call, Reply::text(csv))
        }
        "export_csv" => now(call, export_csv(app, args)),
        "export_accubid" => now(call, export_accubid(app, args)),
        "export_marked_pdf" => export_marked(app, args, call),
        "save_takeoff" => now(call, save_takeoff(app, args)),
        "open_takeoff" => now(call, open_takeoff(app, args)),
        "add_drawings" => now(call, add_drawings(app, args)),
        "undo" => now(call, undo(app, false)),
        "redo" => now(call, undo(app, true)),
        "set_unit" => now(call, set_unit(app, args)),
        "rename_sheet" => now(call, rename_sheet(app, args)),
        "read_sheet_numbers" => read_sheet_numbers(app, call),
        "set_sheet_zone" => now(call, set_sheet_zone(app, args)),
        "remove_sheet" => now(call, remove_sheet(app, args)),
        "find_drawn_twice" => find_drawn_twice(app, call),
        "replace_with_revision" => replace_with_revision(app, args, call),
        "revision_changes" => revision_changes(app, args, call),
        "new_item" => now(call, new_item(app, args)),
        "update_item" => now(call, update_item(app, args)),
        "list_marks" => now(call, list_marks(app, args)),
        "add_marks" => now(call, add_marks(app, args)),
        "remove_marks" => now(call, remove_marks(app, args)),
        "move_mark" => now(call, move_mark(app, args)),
        "set_symbol_options" => set_symbol_options(app, args, call),
        "count_again" => count_again(app, args, call),
        "find_tags" => find_tags(app, call),
        "set_length_extras" => now(call, set_length_extras(app, args)),
        "name_measurement" => now(call, name_measurement(app, args)),
        "remove_measurement" => now(call, remove_measurement(app, args)),
        "add_area" => add_area(app, args, call),
        "add_cutout" => now(call, add_cutout(app, args)),
        "clear_cutouts" => now(call, clear_cutouts(app, args)),
        other => Err(Box::new((
            call,
            format!("There is no tool called {other}."),
        ))),
    }
}

// ---- helpers ----

/// A path argument. It must be absolute: a relative one would be taken from wherever StubUp
/// was started, not from where Claude is working.
fn path_arg(args: &Args, key: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(args.text(key)?);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(format!(
            "`{key}` must be an absolute path, not {}.",
            path.display()
        ))
    }
}

/// A file for a tool to write: an absolute path ending in `extension`, that is either not there
/// yet, was written by these tools earlier in this session, or is `own` (the takeoff's own
/// file). The model may have been steered by text in a drawing, so it must not be able to
/// replace the user's other files.
fn output_path(
    app: &App,
    args: &Args,
    key: &str,
    extension: &str,
    own: Option<&Path>,
) -> Result<PathBuf, String> {
    let path = path_arg(args, key)?;
    let fits = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(extension));
    if !fits {
        return Err(format!(
            "`{key}` must be a file ending in .{extension}, not {}.",
            path.display()
        ));
    }
    // A link left where the file would go counts as something there.
    let there = std::fs::symlink_metadata(&path).is_ok();
    if there && !app.ai.written.contains(&path) && own != Some(path.as_path()) {
        return Err(format!(
            "{} is already there, and these tools did not write it: it was not replaced. Choose a new file name, or ask the user whether to replace it.",
            path.display()
        ));
    }
    Ok(path)
}

/// Run something that reports through the status bar, and give back what it said, leaving
/// the status bar as it was.
fn said<T>(app: &mut App, f: impl FnOnce(&mut App) -> T) -> (T, String) {
    let status = std::mem::take(&mut app.status);
    let result = f(app);
    (result, std::mem::replace(&mut app.status, status))
}

/// The item, if it is of the kind wanted.
fn item_of(job: &Job, id: u64, kind: Kind) -> Result<(), String> {
    match job.item(id) {
        None => Err(format!(
            "There is no item {id}. get_takeoff lists the items."
        )),
        Some(i) if i.what() != kind => {
            Err(format!("{} is a {:?} item, not a {kind:?} item.", i.name, i.what()).to_lowercase())
        }
        Some(_) => Ok(()),
    }
}

/// Read every sheet (on another thread), keep what `per_page` takes from each as it is read,
/// do `work` with those and the number of sheets that could not be read, and come back to the
/// window's thread for `then` to answer.
///
/// Only what `per_page` keeps is held for the whole set: a sheet's linework can be millions of
/// segments, too many to hold for every sheet of a large set at once.
fn with_all_pages<T: Send + 'static, R: Send + 'static>(
    app: &mut App,
    call: Call,
    per_page: impl Fn(u64, Arc<Page>) -> T + Send + 'static,
    work: impl FnOnce(Vec<(u64, T)>, usize) -> R + Send + 'static,
    then: impl FnOnce(&mut App, R, Call) + Send + 'static,
) -> Started {
    if app.job.sheets.is_empty() {
        return Err(Box::new((
            call,
            "The takeoff has no drawings yet.".to_string(),
        )));
    }
    let tasks: Vec<SheetTask> = app.sheet_tasks();
    let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
    std::thread::spawn(move || {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut open: HashMap<PathBuf, Option<Document>> = HashMap::new();
            let mut pages = Vec::new();
            let mut skipped = 0;
            for (sheet, file, index, cached) in tasks {
                let page = cached.or_else(|| {
                    let doc = open
                        .entry(file.clone())
                        .or_insert_with(|| takeoff::open(&file).ok());
                    Some(Arc::new(takeoff::extract_page(doc.as_ref()?, index).ok()?))
                });
                match page {
                    Some(page) => pages.push((sheet, per_page(sheet, page))),
                    None => skipped += 1,
                }
            }
            work(pages, skipped)
        }));
        let _ = tx.send(Msg::Ai(Box::new(move |app: &mut App| match done {
            Ok(result) => then(app, result, call),
            Err(_) => call.answer(Reply::fail("The tool stopped unexpectedly.")),
        })));
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
    Ok(())
}

/// A page with only its text kept, for a search across sheets that needs nothing else. A page
/// the window also holds is shared, not copied, and kept whole.
fn text_only(page: Arc<Page>) -> Arc<Page> {
    Arc::try_unwrap(page).map_or_else(|shared| shared, |own| Arc::new(crate::text_only(own)))
}

fn unread(skipped: usize) -> String {
    if skipped > 0 {
        format!(
            " {} could not be read and {} NOT looked at.",
            count(skipped, "sheet"),
            if skipped == 1 { "was" } else { "were" }
        )
    } else {
        String::new()
    }
}

// ---- quantities and files ----

fn export_csv(app: &mut App, args: &Args) -> Result<String, String> {
    let path = output_path(app, args, "path", "csv", None)?;
    std::fs::write(&path, app.job.csv()).map_err(|e| format!("{}: {e}", path.display()))?;
    app.ai.written.insert(path.clone());
    Ok(format!("Quantities written to {}.", path.display()))
}

fn export_accubid(app: &mut App, args: &Args) -> Result<String, String> {
    let path = output_path(app, args, "path", "csv", None)?;
    let csv = app.job.accubid_csv();
    std::fs::write(&path, &csv).map_err(|e| format!("{}: {e}", path.display()))?;
    app.ai.written.insert(path.clone());
    let uncoded = app
        .job
        .items
        .iter()
        .filter(|i| i.code.trim().is_empty())
        .count();
    Ok(format!(
        "{} written to {}.{}",
        count(csv.lines().count().saturating_sub(1), "row"),
        path.display(),
        if uncoded > 0 {
            format!(
                " {} {} no code, so {} Part column is empty.",
                count(uncoded, "item"),
                if uncoded == 1 { "has" } else { "have" },
                if uncoded == 1 { "its" } else { "their" }
            )
        } else {
            String::new()
        }
    ))
}

fn export_marked(app: &mut App, args: &Args, call: Call) -> Started {
    let dir = arg!(call, path_arg(args, "folder"));
    if app.job.sheets.is_empty() {
        return Err(Box::new((
            call,
            "The takeoff has no drawings yet.".to_string(),
        )));
    }
    // The marked copies are named after the drawings, so a folder with anything in it could
    // have the user's files written over. A link there counts as something there.
    let free = match std::fs::symlink_metadata(&dir) {
        Err(_) => true,
        Ok(_) if app.ai.written.contains(&dir) => true,
        Ok(m) => m.is_dir() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()),
    };
    if !free {
        return Err(Box::new((
            call,
            format!(
                "{} is already there and not empty, and these tools did not write into it: nothing was written. Choose a new folder, or ask the user.",
                dir.display()
            ),
        )));
    }
    // Writing every drawing takes a while on a big set: not on the window's thread.
    let job = app.job.clone();
    let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
    std::thread::spawn(move || {
        let done = std::fs::create_dir_all(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))
            .and_then(|()| {
                std::panic::catch_unwind(|| takeoff::markup::export(&job, &dir))
                    .map_err(|_| "Writing the marked-up PDFs stopped unexpectedly.".to_string())?
                    .map_err(|e| format!("Couldn't write the marked-up PDFs: {e}"))
            });
        let _ = tx.send(Msg::Ai(Box::new(move |app: &mut App| {
            // Whatever was written there, even part-way, is this session's to write again.
            app.ai.written.insert(dir);
            call.answer(simple(done.map(|files| {
                let list: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
                format!(
                    "Wrote {}:\n{}",
                    count(list.len(), "marked-up PDF"),
                    list.join("\n")
                )
            })));
        })));
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
    Ok(())
}

fn save_takeoff(app: &mut App, args: &Args) -> Result<String, String> {
    let path = match args.0.get("path") {
        Some(Value::String(_)) => output_path(app, args, "path", "json", app.job_path.as_deref())?,
        _ => app.job_path.clone().ok_or(
            "The takeoff has not been saved before: give a `path` ending in .json, best beside the drawings.",
        )?,
    };
    match said(app, |app| app.save_job(&path)) {
        (true, _) => {
            app.ai.written.insert(path.clone());
            app.status = format!("Saved {}", path.display());
            Ok(format!("Saved {}.", path.display()))
        }
        (false, why) => Err(why),
    }
}

fn open_takeoff(app: &mut App, args: &Args) -> Result<String, String> {
    let path = path_arg(args, "path")?;
    // Throwing away the user's work is theirs to decide, in the window: never the model's.
    if app.dirty {
        return Err("The takeoff that is open has unsaved changes, so nothing was opened. Save them with save_takeoff first, or ask the user to save or discard them in StubUp's window.".to_string());
    }
    // Calls waiting on the takeoff being replaced have nothing left to wait for.
    let ((), report) = said(app, |app| app.open_job(&path));
    if app.job_path.as_deref() == Some(path.as_path()) && !app.dirty {
        app.ai.found.clear();
        app.status = report;
        Ok(format!(
            "Opened {}: {}, {}. Ids are this takeoff's own: call get_takeoff.",
            path.display(),
            count(app.job.sheets.len(), "sheet"),
            count(app.job.items.len(), "item")
        ))
    } else {
        Err(report)
    }
}

fn add_drawings(app: &mut App, args: &Args) -> Result<String, String> {
    let files: Vec<PathBuf> = args
        .0
        .get("files")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    if files.is_empty() {
        return Err("`files` must list at least one PDF.".to_string());
    }
    if let Some(relative) = files.iter().find(|f| !f.is_absolute()) {
        return Err(format!("Give absolute paths, not {}.", relative.display()));
    }
    let known: Vec<u64> = app.job.sheets.iter().map(|s| s.id).collect();
    let ((), report) = said(app, |app| app.add_files(&files));
    let new: Vec<Value> = app
        .job
        .sheets
        .iter()
        .filter(|s| !known.contains(&s.id))
        .map(|s| json!({"id": s.id, "name": s.name}))
        .collect();
    app.status = report.clone();
    if new.is_empty() {
        Err(format!(
            "No sheets were added. {report} (A page that is already a sheet is not added twice.)"
        ))
    } else {
        Ok(format!("{report} New sheets: {}", Value::from(new)))
    }
}

fn undo(app: &mut App, redo: bool) -> Result<String, String> {
    let can = if redo { app.can_redo() } else { app.can_undo() };
    if !can {
        return Err(if redo {
            "There is nothing to redo."
        } else {
            "There is nothing to undo."
        }
        .to_string());
    }
    if redo {
        app.redo();
    } else {
        app.undo();
    }
    Ok(format!(
        "{}. The takeoff now has {}, {} and {}; call get_takeoff to see it.",
        if redo { "Redone" } else { "Undone" },
        count(app.job.sheets.len(), "sheet"),
        count(app.job.items.len(), "item"),
        count(app.job.regions.len(), "region")
    ))
}

fn set_unit(app: &mut App, args: &Args) -> Result<String, String> {
    let text = args.text("unit")?;
    let unit = Unit::parse(&text)
        .filter(|u| matches!(u, Unit::Ft | Unit::In | Unit::M | Unit::Mm))
        .ok_or_else(|| format!("`unit` is ft, in, m or mm, not {text}."))?;
    edited(app, |job| {
        job.unit = unit;
        Ok(())
    })?;
    Ok(format!("Lengths are now reported in {}.", unit.name()))
}

// ---- sheets ----

fn rename_sheet(app: &mut App, args: &Args) -> Result<String, String> {
    let (sheet, name) = (args.id("sheet")?, args.name("name")?);
    edited(app, |job| job.rename_sheet(sheet, &name))?;
    Ok(format!("Sheet {sheet} is now called {name}."))
}

fn read_sheet_numbers(app: &mut App, call: Call) -> Started {
    with_all_pages(
        app,
        call,
        |_, page| takeoff::text::sheet_number(&page),
        |read: Vec<(u64, Option<String>)>, skipped| (read, skipped),
        |app, (read, skipped), call| {
            let list: Vec<Value> = read
                .iter()
                .map(|(sheet, number)| {
                    json!({
                        "sheet": sheet,
                        "name_now": app.job.sheet(*sheet).map(|s| s.name.clone()),
                        "number_read": number,
                    })
                })
                .collect();
            call.answer(Reply::text(format!(
                "Sheet numbers as read from the title blocks (null where none could be read).{} {}",
                unread(skipped),
                Value::from(list)
            )));
        },
    )
}

fn set_sheet_zone(app: &mut App, args: &Args) -> Result<String, String> {
    let sheet = args.id("sheet")?;
    let zone = args
        .0
        .get("zone")
        .and_then(Value::as_str)
        .ok_or("`zone` must be text (empty for no zone)")?
        .trim()
        .to_string();
    plain("zone", &zone)?;
    edited(app, |job| job.set_sheet_zone(sheet, &zone))?;
    Ok(if zone.is_empty() {
        format!("Sheet {sheet} is in no zone.")
    } else {
        format!("Sheet {sheet} is in zone {zone}.")
    })
}

fn remove_sheet(app: &mut App, args: &Args) -> Result<String, String> {
    let sheet = args.id("sheet")?;
    let Some(name) = app.job.sheet(sheet).map(|s| s.name.clone()) else {
        return Err(format!("There is no sheet with id {sheet}."));
    };
    edited(app, |job| {
        job.remove_sheet(sheet);
        Ok(())
    })?;
    app.pages.remove(&sheet);
    app.close_unused_docs();
    if app.current == Some(sheet) {
        app.current = None;
        if let Some(first) = app.job.sheets.first().map(|s| s.id) {
            app.show_sheet(first);
        }
    }
    Ok(format!(
        "{name} removed, with what was taken off it. Undo brings it back."
    ))
}

fn find_drawn_twice(app: &mut App, call: Call) -> Started {
    if app.job.sheets.len() < 2 {
        return Err(Box::new((
            call,
            "Finding what is drawn twice needs at least two sheets.".to_string(),
        )));
    }
    let zones: HashMap<u64, String> = app
        .job
        .sheets
        .iter()
        .map(|s| (s.id, s.zone.clone()))
        .collect();
    with_all_pages(
        app,
        call,
        |_, page| columns(&page),
        move |pages: Vec<(u64, Vec<GridLine>)>, skipped| {
            let mut gridless = 0;
            let grids: Vec<(u64, &str, Vec<GridLine>)> = pages
                .into_iter()
                .filter_map(|(sheet, lines)| {
                    if lines.is_empty() {
                        gridless += 1;
                        return None;
                    }
                    Some((sheet, zones.get(&sheet).map_or("", String::as_str), lines))
                })
                .collect();
            let sheets: Vec<Gridded> = grids
                .iter()
                .map(|(sheet, zone, lines)| Gridded {
                    sheet: *sheet,
                    zone,
                    lines,
                })
                .collect();
            (duplicates(&sheets), gridless, skipped)
        },
        |app, (found, gridless, skipped): (Vec<Duplicate>, usize, usize), call| {
            let list: Vec<Value> = found
                .iter()
                .filter(|d| app.job.sheet(d.sheet).is_some())
                .map(|d| {
                    json!({
                        "sheet": d.sheet,
                        "rect": rc(d.rect),
                        "also_shown_on_sheet": d.other,
                        "between_grids": format!(
                            "{}–{} × {}–{}",
                            d.overlap.across[0], d.overlap.across[1], d.overlap.down[0], d.overlap.down[1]
                        ),
                        "counted_symbols_inside": app.job.counted_inside(d.sheet, d.rect),
                        "same_grid_on_both": d.overlap.whole,
                        "already_left_out": app.left_out(d.sheet, d.rect),
                    })
                })
                .collect();
            let mut notes = unread(skipped);
            if gridless > 0 {
                notes.push_str(&format!(
                    " {} {} no column grid that could be read.",
                    count(gridless, "sheet"),
                    if gridless == 1 { "has" } else { "have" }
                ));
            }
            call.answer(Reply::text(if list.is_empty() {
                format!("No two sheets share column lines.{notes}")
            } else {
                format!(
                    "{} also drawn on an earlier sheet.{notes} Where `same_grid_on_both` is true it is usually another floor or trade, not a repeat. {}",
                    count(list.len(), "area"),
                    Value::from(list)
                )
            }));
        },
    )
}

fn replace_with_revision(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let file = arg!(call, path_arg(args, "file"));
    let Some(same_page) = app.job.sheet(sheet).map(|s| s.page) else {
        return Err(Box::new((
            call,
            format!("There is no sheet with id {sheet}."),
        )));
    };
    let page = match args.0.get("page").and_then(Value::as_u64) {
        Some(0) => {
            return Err(Box::new((call, "`page` counts from 1.".to_string())));
        }
        Some(n) => n as usize - 1,
        None => same_page,
    };
    match app.pages_of(&file) {
        Ok(pages) if page >= pages => {
            return Err(Box::new((
                call,
                format!(
                    "{} has {}; there is no page {}.",
                    file.display(),
                    count(pages, "page"),
                    page + 1
                ),
            )));
        }
        Ok(_) => {}
        Err(e) => {
            return Err(Box::new((
                call,
                format!("Couldn't open {}: {e}", file.display()),
            )));
        }
    }
    let all = args.flag("all_sheets_of_the_pdf", false);
    let (done, report) = said(app, |app| app.revise(sheet, &file, page, all));
    if !done {
        return Err(Box::new((call, report)));
    }
    app.status = report.clone();
    // The answer waits for the recount the revision started.
    app.ai.pending.push(Pending {
        ready: Box::new(|app| app.counting.is_empty()),
        finish: Box::new(move |app| {
            let counted = app.totals();
            let totals: Vec<Value> = app
                .job
                .items
                .iter()
                .filter(|i| i.is_count())
                .map(|i| json!({"item": i.id, "name": i.name, "total": counted.count_total(i.id)}))
                .collect();
            Reply::text(format!(
                "{report} Counts now: {}. See what changed with revision_changes.",
                Value::from(totals)
            ))
        }),
        call,
    });
    Ok(())
}

fn revision_changes(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let previous = match app.job.sheet(sheet) {
        None => {
            return Err(Box::new((
                call,
                format!("There is no sheet with id {sheet}."),
            )));
        }
        Some(s) => match &s.previous {
            Some(p) => p.clone(),
            None => {
                return Err(Box::new((
                    call,
                    "That sheet has not been replaced with a revision.".to_string(),
                )));
            }
        },
    };
    with_page(
        app,
        call,
        sheet,
        move |new| {
            let old = takeoff::open(&previous.file)
                .and_then(|doc| takeoff::extract_page(&doc, previous.page))
                .map_err(|e| format!("The earlier drawing could not be read: {e}"))?;
            Ok(takeoff::revise::diff(&old, new, 0.5))
        },
        move |app, diff, call| {
            if diff.is_empty() {
                call.answer(Reply::text(
                    "The revision's linework and text are the same as before.",
                ));
                return;
            }
            let touched = takeoff::revise::affected(&app.job, sheet, &diff);
            let boxes: Vec<Value> = diff.boxes.iter().take(LIST_LIMIT).map(|b| rc(*b)).collect();
            call.answer(Reply::text(
                json!({
                    "places_changed": diff.boxes.len(),
                    "lines_added": diff.added.len(),
                    "lines_removed": diff.removed.len(),
                    "text_added_or_changed": diff.added_text.len(),
                    "text_removed": diff.removed_text.len(),
                    "marks_and_measurements_in_changed_places": touched,
                    "boxes": boxes,
                })
                .to_string(),
            ));
        },
    );
    Ok(())
}

// ---- items ----

fn new_item(app: &mut App, args: &Args) -> Result<String, String> {
    let name = args.name("name")?;
    let kind = args.text("kind")?;
    let id = edited(app, |job| {
        Ok(match kind.as_str() {
            "count" => job.add_count(&name),
            "length" => job.add_length(&name),
            "area" => job.add_area(&name),
            "volume" => job.add_volume(&name),
            other => {
                return Err(takeoff::TakeoffError::Invalid(format!(
                    "`kind` is count, length, area or volume, not {other}"
                )));
            }
        })
    })?;
    app.active = Some(id);
    Ok(json!({"item": id, "name": name, "kind": kind}).to_string())
}

fn color_of(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

fn update_item(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("item")?;
    if app.job.item(id).is_none() {
        return Err(format!("There is no item {id}."));
    }
    let name = args
        .0
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let color = match args.0.get("color").and_then(Value::as_str) {
        Some(text) => Some(color_of(text).ok_or("`color` must be like #2ea043.")?),
        None => None,
    };
    let hidden = args.0.get("hidden").and_then(Value::as_bool);
    let group = args
        .0
        .get("group")
        .and_then(Value::as_str)
        .map(str::to_string);
    let code = args
        .0
        .get("code")
        .and_then(Value::as_str)
        .map(str::to_string);
    for (key, text) in [("name", &name), ("group", &group), ("code", &code)] {
        if let Some(text) = text {
            plain(key, text)?;
        }
    }
    if name.is_none() && color.is_none() && hidden.is_none() && group.is_none() && code.is_none() {
        return Err(
            "Give a `name`, a `group`, a `code`, a `color` or `hidden` to change.".to_string(),
        );
    }
    edited(app, |job| {
        if let Some(name) = &name {
            job.rename_item(id, name)?;
        }
        if let Some(group) = &group {
            job.set_item_group(id, group)?;
        }
        if let Some(code) = &code {
            job.set_item_code(id, code)?;
        }
        if let Some(item) = job.item_mut(id) {
            if let Some(color) = color {
                item.color = color;
            }
            if let Some(hidden) = hidden {
                item.hidden = hidden;
            }
        }
        Ok(())
    })?;
    if hidden == Some(true) && app.selected.is_some_and(|s| s.0 == id) {
        app.selected = None;
    }
    let item = app.job.item(id).ok_or("The item is gone.")?;
    Ok(json!({
        "item": id,
        "name": item.name,
        "group": item.group,
        "code": item.code,
        "color": format!("#{:02x}{:02x}{:02x}", item.color[0], item.color[1], item.color[2]),
        "hidden": item.hidden,
    })
    .to_string())
}

// ---- counting by hand ----

/// How a mark stands, for an answer.
fn mark_state(job: &Job, mark: &Mark) -> &'static str {
    if mark.excluded {
        "removed by hand"
    } else if job.counts(mark) {
        "counted"
    } else {
        "left out by a region"
    }
}

fn list_marks(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("item")?;
    item_of(&app.job, id, Kind::Count)?;
    let only = args.0.get("sheet").and_then(Value::as_u64);
    let job = &app.job;
    let marks: Vec<&Mark> = job
        .item(id)
        .and_then(|i| i.count())
        .map(|c| {
            c.marks
                .iter()
                .filter(|m| only.is_none_or(|s| m.sheet == s))
                .collect()
        })
        .unwrap_or_default();
    let counted = marks.iter().filter(|m| job.counts(m)).count();
    let list: Vec<Value> = marks
        .iter()
        .take(LIST_LIMIT)
        .map(|m| {
            json!({
                "mark": m.id,
                "sheet": m.sheet,
                "at": pt(m.at),
                "from": if m.auto { "found" } else { "added by hand" },
                "state": mark_state(job, m),
            })
        })
        .collect();
    Ok(format!(
        "{}, {counted} counted{}: {}",
        count(marks.len(), "mark"),
        if marks.len() > LIST_LIMIT {
            format!(" (the first {LIST_LIMIT} listed; give a `sheet` to narrow it)")
        } else {
            String::new()
        },
        Value::from(list)
    ))
}

fn points_arg(args: &Args, key: &str) -> Vec<Point> {
    args.0
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(point_of).collect())
        .unwrap_or_default()
}

fn add_marks(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, sheet) = (args.id("item")?, args.id("sheet")?);
    item_of(&app.job, id, Kind::Count)?;
    let points = points_arg(args, "points");
    if points.is_empty() {
        return Err("`points` must list at least one point: [[x, y]].".to_string());
    }
    let before = app.totals().count_total(id);
    let (added, restored, already) = edited(app, |job| {
        let radius = job.mark_radius(id);
        let (mut added, mut restored, mut already) = (0, 0, 0);
        for p in &points {
            match job.mark_at(id, sheet, *p, radius).map(|m| m.excluded) {
                // Counted there already: a second click would take it out again.
                Some(false) => already += 1,
                Some(true) => {
                    job.toggle_mark(id, sheet, *p)?;
                    restored += 1;
                }
                None => {
                    job.toggle_mark(id, sheet, *p)?;
                    added += 1;
                }
            }
        }
        Ok((added, restored, already))
    })?;
    app.active = Some(id);
    app.set_hidden(id, false);
    show(app, sheet);
    let total = app.totals().count_total(id);
    Ok(format!(
        "{} added, {restored} removed {} put back, {already} already counted there. The count went from {before} to {total}.",
        count(added, "mark"),
        if restored == 1 { "one" } else { "ones" }
    ))
}

fn remove_marks(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("item")?;
    item_of(&app.job, id, Kind::Count)?;
    let mut ids: Vec<u64> = args
        .0
        .get("marks")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    let points = points_arg(args, "points");
    let mut missed = 0;
    if !points.is_empty() {
        let sheet = args
            .id("sheet")
            .map_err(|_| "`points` needs the `sheet` they are on.".to_string())?;
        let radius = app.job.mark_radius(id);
        for p in &points {
            match app.job.mark_at(id, sheet, *p, radius) {
                Some(m) if !m.excluded => ids.push(m.id),
                _ => missed += 1,
            }
        }
    }
    if ids.is_empty() {
        return Err(if missed > 0 {
            "Nothing is counted at those points. list_marks shows where the marks are.".to_string()
        } else {
            "Give `marks` (ids) or `points` with a `sheet`.".to_string()
        });
    }
    ids.sort_unstable();
    ids.dedup();
    let before = app.totals().count_total(id);
    let removed = edited(app, |job| {
        let Some(ItemKind::Count(c)) = job.item_mut(id).map(|i| &mut i.kind) else {
            return Ok(0);
        };
        let mut removed = 0;
        // A found hit is kept, marked as removed, so a recount doesn't bring it back; a mark
        // added by hand is simply taken away.
        for m in c.marks.iter_mut().filter(|m| ids.contains(&m.id)) {
            if m.auto && !m.excluded {
                m.excluded = true;
                removed += 1;
            }
        }
        let hand = c.marks.len();
        c.marks.retain(|m| m.auto || !ids.contains(&m.id));
        Ok(removed + (hand - c.marks.len()))
    })?;
    let total = app.totals().count_total(id);
    Ok(format!(
        "{} removed{}. The count went from {before} to {total}.",
        count(removed, "mark"),
        if missed > 0 {
            format!(" ({} had nothing counted there)", count(missed, "point"))
        } else {
            String::new()
        }
    ))
}

fn move_mark(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, mark, to) = (args.id("item")?, args.id("mark")?, args.point("to")?);
    item_of(&app.job, id, Kind::Count)?;
    let now = edited(app, |job| job.move_mark(id, mark, to))?;
    Ok(json!({"mark": now, "at": pt(to)}).to_string())
}

fn set_symbol_options(app: &mut App, args: &Args, call: Call) -> Started {
    let id = arg!(call, args.id("item"));
    arg!(call, item_of(&app.job, id, Kind::Count));
    let rotation = match args.0.get("rotation").and_then(Value::as_str) {
        None => None,
        Some("any") => Some(Rotation::Any),
        Some("right_angles") => Some(Rotation::RightAngles),
        Some("none") => Some(Rotation::None),
        Some(other) => {
            return Err(Box::new((
                call,
                format!("`rotation` is any, right_angles or none, not {other}."),
            )));
        }
    };
    let clutter = args.0.get("max_clutter").cloned();
    let (tolerance, min_score) = (args.number("tolerance"), args.number("min_score"));
    let mirror = args.0.get("mirror").and_then(Value::as_bool);
    let strokes = args.0.get("strokes_only").and_then(Value::as_bool);
    let done = edited(app, |job| {
        let symbol = match job.item_mut(id).map(|i| &mut i.kind) {
            Some(ItemKind::Count(c)) => c.symbol.as_mut(),
            _ => None,
        };
        let Some(s) = symbol else {
            return Err(takeoff::TakeoffError::Invalid(
                "that item counts text or hand marks, not a symbol: there is nothing to match"
                    .into(),
            ));
        };
        if let Some(v) = tolerance {
            s.tolerance = v.clamp(0.1, 3.0);
        }
        if let Some(v) = min_score {
            s.min_score = v.clamp(0.5, 1.0);
        }
        if let Some(r) = rotation {
            s.rotation = r;
        }
        if let Some(m) = mirror {
            s.mirror = m;
        }
        if let Some(v) = strokes {
            s.strokes_only = v;
        }
        match &clutter {
            Some(Value::Null) => s.max_clutter = None,
            Some(v) => {
                if let Some(limit) = v.as_f64().filter(|l| l.is_finite()) {
                    s.max_clutter = Some(limit.clamp(0.0, 3.0));
                }
            }
            None => {}
        }
        Ok(())
    });
    if let Err(e) = done {
        return Err(Box::new((call, e)));
    }
    app.stale.remove(&id);
    let ((), _) = said(app, |app| app.start_count(id));
    when_counted(app, id, call);
    Ok(())
}

fn count_again(app: &mut App, args: &Args, call: Call) -> Started {
    let id = arg!(call, args.id("item"));
    arg!(call, item_of(&app.job, id, Kind::Count));
    if !app.searchable().contains(&id) {
        return Err(Box::new((
            call,
            "That item has no symbol or text to look for: its marks were added by hand."
                .to_string(),
        )));
    }
    let ((), _) = said(app, |app| app.start_count(id));
    when_counted(app, id, call);
    Ok(())
}

fn find_tags(app: &mut App, call: Call) -> Started {
    with_all_pages(
        app,
        call,
        |_, page| text_only(page),
        |pages: Vec<(u64, Arc<Page>)>, skipped| {
            let refs: Vec<&Page> = pages.iter().map(|p| p.1.as_ref()).collect();
            (takeoff::text::tags(&refs, TAG_LIMIT), skipped)
        },
        |app, (tags, skipped), call| {
            let counted: Vec<String> = app
                .job
                .items
                .iter()
                .filter_map(|i| i.count()?.text.as_ref())
                .map(|q| q.text.to_uppercase())
                .collect();
            if tags.is_empty() {
                call.answer(Reply::text(format!(
                    "No tags were found.{} Text drawn as linework is not seen; count a tag by name with count_text.",
                    unread(skipped)
                )));
                return;
            }
            let mut out = format!(
                "{} found, most frequent first: how often each is written, and on how many sheets.{}\n",
                count(tags.len(), "tag"),
                unread(skipped)
            );
            for t in &tags {
                out.push_str(&format!(
                    "{}: {} on {}{}\n",
                    t.text,
                    t.count(),
                    count(t.pages(), "sheet"),
                    if counted.contains(&t.text.to_uppercase()) {
                        " (already a count item)"
                    } else {
                        ""
                    }
                ));
            }
            call.answer(Reply::text(out));
        },
    )
}

// ---- lengths ----

fn set_length_extras(app: &mut App, args: &Args) -> Result<String, String> {
    let id = args.id("item")?;
    item_of(&app.job, id, Kind::Length)?;
    let drop: Option<Option<Depth>> = match args.0.get("drop").and_then(Value::as_str) {
        None => None,
        Some(text) if text.trim().is_empty() => Some(None),
        Some(text) => Some(Some(app.job.parse_depth(text).map_err(|e| e.to_string())?)),
    };
    let drop_for = match args.0.get("one_drop_per_counted") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => {
            let count = v
                .as_u64()
                .ok_or("`one_drop_per_counted` must be a count item's id or null.")?;
            item_of(&app.job, count, Kind::Count)?;
            Some(Some(count))
        }
    };
    let (multiplier, waste) = (args.number("multiplier"), args.number("waste_percent"));
    let per_run = args.0.get("drops_per_run").and_then(Value::as_u64);
    edited(app, |job| {
        if let Some(ItemKind::Length(l)) = job.item_mut(id).map(|i| &mut i.kind) {
            if let Some(v) = multiplier {
                l.multiplier = v.clamp(1.0, 500.0);
            }
            if let Some(v) = waste {
                l.waste = v.clamp(0.0, 100.0);
            }
            if let Some(d) = drop {
                l.drop = d;
            }
            if let Some(n) = per_run {
                l.drops_per_run = n.min(20) as u32;
            }
            if let Some(f) = drop_for {
                l.drop_for = f;
            }
        }
        Ok(())
    })?;
    let summary = app.summary();
    let (measured, unscaled) = summary.length_total(id);
    let l = app
        .job
        .item(id)
        .and_then(|i| i.length())
        .ok_or("The item is gone.")?;
    Ok(json!({
        "item": id,
        "multiplier": l.multiplier,
        "waste_percent": l.waste,
        "drop": l.drop.as_ref().map(|d| d.text.clone()),
        "drops_per_run": l.drops_per_run,
        "one_drop_per_counted": l.drop_for,
        "measured": r1(measured),
        "length_to_order": r1(summary.order_total(id)),
        "unit": app.job.unit.name(),
        "sheets_without_a_scale": unscaled,
    })
    .to_string())
}

fn name_measurement(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, measurement) = (args.id("item")?, args.id("measurement")?);
    let name = args
        .0
        .get("name")
        .and_then(Value::as_str)
        .ok_or("`name` must be text (empty to clear it)")?
        .to_string();
    plain("name", &name)?;
    edited(app, |job| job.name_measurement(id, measurement, &name))?;
    Ok(if name.trim().is_empty() {
        "Name cleared.".to_string()
    } else {
        format!("Measurement {measurement} is called {}.", name.trim())
    })
}

fn remove_measurement(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, measurement) = (args.id("item")?, args.id("measurement")?);
    let Some(item) = app.job.item(id) else {
        return Err(format!("There is no item {id}."));
    };
    let has = item
        .length()
        .is_some_and(|l| l.runs.iter().any(|r| r.id == measurement))
        || item
            .shapes()
            .is_some_and(|s| s.iter().any(|s| s.id == measurement));
    if !has {
        return Err(format!(
            "{} has no run or shape {measurement}. get_takeoff lists them.",
            item.name
        ));
    }
    edited(app, |job| {
        if !job.remove_run(id, measurement) {
            job.remove_shape(id, measurement);
        }
        Ok(())
    })?;
    app.selected = None;
    Ok("Measurement removed.".to_string())
}

// ---- areas and volumes ----

/// The shape given as `polygon`, `rect` or `circle`.
fn outline_arg(args: &Args) -> Result<Outline, String> {
    let has = |key: &str| args.0.get(key).is_some_and(|v| !v.is_null());
    match (has("polygon"), has("rect"), has("circle")) {
        (true, false, false) => {
            let points = points_arg(args, "polygon");
            if points.len() < 3 {
                return Err("`polygon` needs at least three corners: [[x, y], …].".to_string());
            }
            Ok(Outline::Polygon { points })
        }
        (false, true, false) => Ok(Outline::Rect {
            rect: args.rect("rect")?,
        }),
        (false, false, true) => {
            let circle = Args(&args.0["circle"]);
            let radius = circle
                .number("radius")
                .filter(|r| *r > 0.0)
                .ok_or("`circle` needs a `radius` in points.")?;
            Ok(Outline::Circle {
                center: circle.point("center")?,
                radius,
            })
        }
        _ => Err("Give exactly one of `polygon`, `rect` or `circle`.".to_string()),
    }
}

/// An outline with its corners moved onto the drawing where it has linework nearby.
fn snapped(outline: Outline, page: &Page, snapper: &Snapper) -> Outline {
    let snap = |p: Point| snapper.snap(page, p, 4.0).point;
    match outline {
        Outline::Polygon { points } => Outline::Polygon {
            points: points.into_iter().map(snap).collect(),
        },
        Outline::Rect { rect } => {
            let (a, b) = (snap([rect[0], rect[1]]), snap([rect[2], rect[3]]));
            Outline::Rect {
                rect: [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ],
            }
        }
        circle => circle,
    }
}

fn add_area(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let name = arg!(call, args.name("item"));
    let outline = arg!(call, outline_arg(args));
    let depth = args.text("depth").ok();
    if let Some(text) = &depth {
        arg!(call, app.job.parse_depth(text).map_err(|e| e.to_string()));
    }
    let snap = args.flag("snap", true);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            if !snap {
                return Ok(outline);
            }
            Ok(snapped(outline, page, &page.snapper()))
        },
        move |app, outline, call| {
            let kind = if depth.is_some() {
                Kind::Volume
            } else {
                Kind::Area
            };
            let existing = app
                .job
                .items
                .iter()
                .find(|i| i.what() == kind && i.name.eq_ignore_ascii_case(&name))
                .map(|i| i.id);
            let added = edited(app, |job| {
                let item = existing.unwrap_or_else(|| match kind {
                    Kind::Volume => job.add_volume(&name),
                    _ => job.add_area(&name),
                });
                let shape = job.add_shape(item, sheet, outline, depth.as_deref())?;
                Ok((item, shape))
            });
            call.answer(simple(added.map(|(item, shape)| {
                app.active = Some(item);
                app.set_hidden(item, false);
                show(app, sheet);
                shape_report(app, item, shape)
            })));
        },
    );
    Ok(())
}

/// A shape's quantities, for an answer.
fn shape_report(app: &App, item: u64, shape: u64) -> String {
    let found = app
        .job
        .item(item)
        .and_then(|i| i.shapes()?.iter().find(|s| s.id == shape));
    match found {
        Some(s) => json!({
            "item": item,
            "shape": shape,
            "quantity": app.fmt_shape(s),
            "perimeter": app
                .job
                .real(s.sheet, s.outline.perimeter())
                .map(|v| crate::fmt_length(v, app.job.unit)),
            "box": rc(s.outline.bounds()),
            "cut_outs": s.holes.len(),
        })
        .to_string(),
        None => "Added.".to_string(),
    }
}

fn add_cutout(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, shape) = (args.id("item")?, args.id("shape")?);
    let hole = outline_arg(args)?;
    edited(app, |job| job.add_hole(id, shape, hole))?;
    Ok(shape_report(app, id, shape))
}

fn clear_cutouts(app: &mut App, args: &Args) -> Result<String, String> {
    let (id, shape) = (args.id("item")?, args.id("shape")?);
    edited(app, |job| job.clear_holes(id, shape))?;
    Ok(shape_report(app, id, shape))
}
