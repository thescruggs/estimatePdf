//! The chrome around the sheet: toolbar, sheet list, the takeoff list and its details, dialogs.

use std::path::PathBuf;

use egui::{Align, Align2, Color32, Key, Layout, Modifiers, RichText};
use takeoff::{scale::Unit, symbol::Rotation};

use takeoff::job::Kind;

use crate::{App, Dialog, Mode, Named, Scope, ShapeKind, Tool, fmt_length, fmt_quantity};

fn pick_pdfs() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .set_title("Add drawings")
        .add_filter("PDF drawings", &["pdf"])
        .pick_files()
}

fn open_job(app: &mut App) {
    if let Some(path) = rfd::FileDialog::new()
        .set_title("Open takeoff")
        .add_filter("Takeoff", &["json"])
        .pick_file()
    {
        app.open_job(&path);
    }
}

fn save_as(app: &mut App) -> bool {
    let picked = rfd::FileDialog::new()
        .set_title("Save takeoff")
        .add_filter("Takeoff", &["json"])
        .set_file_name("takeoff.json")
        .save_file();
    picked.is_some_and(|path| app.save_job(&path))
}

fn save(app: &mut App) -> bool {
    match app.job_path.clone() {
        Some(path) => app.save_job(&path),
        None => save_as(app),
    }
}

fn export(app: &mut App) {
    if let Some(path) = rfd::FileDialog::new()
        .set_title("Export quantities")
        .add_filter("CSV", &["csv"])
        .set_file_name("takeoff.csv")
        .save_file()
    {
        app.export_csv(&path);
    }
}

/// The name being typed, in place of its row's label. Enter or a click elsewhere applies it;
/// Esc leaves the old name.
fn rename_field(app: &mut App, ui: &mut egui::Ui) {
    let Some(r) = app.rename.as_mut() else {
        return;
    };
    let field = ui.add(egui::TextEdit::singleline(&mut r.text).desired_width(130.0));
    if r.focus {
        r.focus = false;
        field.request_focus();
        // Select the old name, so typing replaces it.
        let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
        let end = egui::text::CCursor::new(r.text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                end,
            )));
        state.store(ui.ctx(), field.id);
    } else if !field.has_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            app.rename = None;
        } else {
            app.commit_rename();
        }
    }
}

pub fn shortcuts(app: &mut App, ui: &mut egui::Ui) {
    let dropped: Vec<PathBuf> = ui.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .collect()
    });
    if !dropped.is_empty() {
        let (jobs, pdfs): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        });
        if let Some(job) = jobs.first() {
            app.open_job(job);
        }
        if !pdfs.is_empty() {
            app.add_files(&pdfs);
        }
    }
    if app.dialog.is_some() || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let pressed = |ui: &mut egui::Ui, m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
    if pressed(ui, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
        || pressed(ui, Modifiers::COMMAND, Key::Y)
    {
        app.redo();
    } else if pressed(ui, Modifiers::COMMAND, Key::Z) {
        app.undo();
    }
    if pressed(ui, Modifiers::COMMAND, Key::S) {
        save(app);
    }
    if pressed(ui, Modifiers::NONE, Key::Escape) {
        if !app.measure.is_empty() {
            app.measure.clear();
        } else if !app.calibrate.is_empty() {
            app.calibrate.clear();
        } else if app.selected.is_some() {
            app.selected = None;
        } else {
            app.set_tool(Tool::Select);
        }
    }
    if pressed(ui, Modifiers::NONE, Key::Enter) && app.tool == Tool::Measure {
        app.finish_measure();
    }
    if pressed(ui, Modifiers::NONE, Key::Backspace) {
        if app.tool == Tool::Measure && !app.measure.is_empty() {
            app.measure.pop();
        } else {
            app.delete_selected();
        }
    }
    if pressed(ui, Modifiers::NONE, Key::Delete) {
        app.delete_selected();
    }
}

pub fn top(app: &mut App, ui: &mut egui::Ui) {
    egui::Panel::top("toolbar").show(ui, |ui| {
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            if ui.button("Add drawings…").clicked()
                && let Some(files) = pick_pdfs()
            {
                app.add_files(&files);
            }
            if ui.button("Open takeoff…").clicked() {
                open_job(app);
            }
            if ui.button("Save").clicked() {
                save(app);
            }
            if ui.button("Save as…").clicked() {
                save_as(app);
            }
            if ui.button("Export CSV…").clicked() {
                export(app);
            }
            ui.separator();
            if ui
                .add_enabled(app.can_undo(), egui::Button::new("Undo"))
                .clicked()
            {
                app.undo();
            }
            if ui
                .add_enabled(app.can_redo(), egui::Button::new("Redo"))
                .clicked()
            {
                app.redo();
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                app.view.fit();
            }
            let mut dark = app.dark;
            if ui
                .checkbox(&mut dark, "Dark sheet")
                .on_hover_text("Show the drawing as light lines on a dark background. Colours keep their hue. Only the view changes, not the PDF.")
                .changed()
            {
                app.set_dark(dark);
            }
        });
        ui.horizontal(|ui| {
            for tool in Tool::ALL {
                if tool == Tool::Measure {
                    measure_menu(app, ui);
                    continue;
                }
                if ui
                    .selectable_label(app.tool == tool, tool.label())
                    .on_hover_text(tool.hint())
                    .clicked()
                {
                    app.set_tool(tool);
                }
            }
            if app.tool == Tool::Measure && app.mode == Mode::Line && !app.measure.is_empty() {
                if ui
                    .add_enabled(app.measure.len() >= 2, egui::Button::new("Finish"))
                    .on_hover_text("Add this run to the selected length (Enter)")
                    .clicked()
                {
                    app.finish_measure();
                }
                if ui.button("Cancel").on_hover_text("Discard this run (Esc)").clicked() {
                    app.measure.clear();
                }
            }
            if app.tool == Tool::Trace {
                ui.checkbox(&mut app.trace_whole_style, "Whole line style on the sheet");
            }
            ui.separator();
            scale_controls(app, ui);
        });
        ui.add_space(3.0);
    });
}

/// The Measure tool's entry in the toolbar: a menu of what to measure.
fn measure_menu(app: &mut App, ui: &mut egui::Ui) {
    let mut pick = None;
    let button =
        egui::Button::selectable(app.tool == Tool::Measure, format!("{} ⏷", app.mode.label()));
    egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        if ui
            .button("Line")
            .on_hover_text("A run, clicked along: a length")
            .clicked()
        {
            pick = Some(Mode::Line);
        }
        ui.menu_button("Area", |ui| {
            for shape in ShapeKind::ALL {
                if ui.button(shape.label()).clicked() {
                    pick = Some(Mode::Area(shape));
                }
            }
        });
        ui.menu_button("Volume", |ui| {
            for shape in ShapeKind::ALL {
                if ui
                    .button(shape.label())
                    .on_hover_text("Draw the shape, then type its height or depth")
                    .clicked()
                {
                    pick = Some(Mode::Volume(shape));
                }
            }
        });
    });
    if let Some(mode) = pick {
        app.set_mode(mode);
    }
}

fn scale_controls(app: &mut App, ui: &mut egui::Ui) {
    let Some(sheet) = app.current else {
        return;
    };
    if app.scale_text_for != Some(sheet) {
        app.scale_text_for = Some(sheet);
        app.scale_text = match app
            .job
            .sheet(sheet)
            .and_then(|s| s.scale.as_ref())
            .map(|s| &s.source)
        {
            Some(takeoff::job::ScaleSource::Typed { text }) => text.clone(),
            _ => String::new(),
        };
    }
    let label = app
        .job
        .sheet(sheet)
        .and_then(|s| s.scale.as_ref())
        .map(|s| s.label());
    ui.label("Scale");
    let field = ui.add(
        egui::TextEdit::singleline(&mut app.scale_text)
            .hint_text("1/8in=1ft or 1:100")
            .desired_width(130.0),
    );
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let text = app.scale_text.clone();
    if (ui
        .button("Set")
        .on_hover_text("Set this sheet's scale")
        .clicked()
        || entered)
        && !text.trim().is_empty()
    {
        app.set_scale(&text, Scope::Sheet);
    }
    if ui.button("Set all sheets").clicked() && !text.trim().is_empty() {
        app.set_scale(&text, Scope::All);
    }
    match label {
        Some(l) => ui.label(RichText::new(l).weak()),
        None => ui.label(
            RichText::new("no scale: lengths show as inches on the sheet")
                .color(Color32::from_rgb(200, 120, 0)),
        ),
    };
    ui.separator();
    ui.label("Report in");
    let before = app.job.unit;
    egui::ComboBox::from_id_salt("unit")
        .width(50.0)
        .selected_text(app.job.unit.name())
        .show_ui(ui, |ui| {
            for unit in [Unit::Ft, Unit::In, Unit::M, Unit::Mm] {
                ui.selectable_value(&mut app.job.unit, unit, unit.name());
            }
        });
    if app.job.unit != before {
        app.dirty = true;
    }
}

pub fn status(app: &mut App, ui: &mut egui::Ui) {
    egui::Panel::bottom("status").show(ui, |ui| {
        ui.horizontal(|ui| {
            if app.busy() {
                ui.spinner();
            }
            ui.label(&app.status);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(format!("{:.0}%", app.view.zoom * 100.0));
                if let Some(h) = app.view.hover {
                    ui.label(format!(
                        "{:.2}, {:.2} in",
                        h.point[0] / 72.0,
                        h.point[1] / 72.0
                    ));
                }
            });
        });
    });
}

pub fn sheets(app: &mut App, ui: &mut egui::Ui) {
    egui::Panel::left("sheets")
        .default_size(190.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.strong(format!("Sheets ({})", app.job.sheets.len()));
            ui.separator();
            let mut show = None;
            let mut remove = None;
            let mut rename = None;
            let rows: Vec<(u64, String, String)> = app
                .job
                .sheets
                .iter()
                .map(|s| {
                    let scale = s
                        .scale
                        .as_ref()
                        .map_or_else(|| "no scale".to_string(), |x| x.label());
                    (s.id, s.name.clone(), scale)
                })
                .collect();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (id, name, scale) in rows {
                        if app
                            .rename
                            .as_ref()
                            .is_some_and(|r| r.what == Named::Sheet(id))
                        {
                            rename_field(app, ui);
                        } else {
                            let row = ui
                                .selectable_label(app.current == Some(id), &name)
                                .on_hover_text("Double-click to rename");
                            if row.double_clicked() {
                                rename = Some(id);
                            } else if row.clicked() {
                                show = Some(id);
                            }
                            row.context_menu(|ui| {
                                if ui.button("Rename").clicked() {
                                    rename = Some(id);
                                }
                                if ui.button("Remove sheet").clicked() {
                                    remove = Some(id);
                                }
                            });
                        }
                        ui.label(RichText::new(format!("   {scale}")).small().weak());
                    }
                });
            if let Some(id) = show {
                app.show_sheet(id);
            }
            if let Some(id) = rename {
                app.start_rename(Named::Sheet(id));
            }
            if let Some(id) = remove {
                app.edit(|job| {
                    job.remove_sheet(id);
                    Ok(())
                });
                app.pages.remove(&id);
                if app.current == Some(id) {
                    app.current = None;
                    if let Some(first) = app.job.sheets.first().map(|s| s.id) {
                        app.show_sheet(first);
                    }
                }
            }
        });
}

enum Act {
    Activate(u64),
    Delete(u64),
    Recount(u64),
    Show(u64),
    Rename(u64),
    /// Select a measurement: `(item, run, sheet)`.
    Select(u64, u64, u64),
    RemoveRun(u64, u64),
}

pub fn items(app: &mut App, ui: &mut egui::Ui) {
    egui::Panel::right("items").default_size(300.0).show(ui, |ui| {
        ui.add_space(4.0);
        ui.strong("Takeoff");
        ui.separator();
        ui.horizontal(|ui| {
            let kinds = [
                (Kind::Count, "+ Count", "A new symbol to count"),
                (Kind::Length, "+ Length", "A new size or type of run to measure"),
                (Kind::Area, "+ Area", "A new area to measure: a slab, a pad, a floor finish"),
                (Kind::Volume, "+ Volume", "A new volume to measure: areas with a height or depth"),
            ];
            for (kind, label, hint) in kinds {
                if ui.button(label).on_hover_text(hint).clicked() {
                    let id = app.new_item(kind);
                    match app.mode_for(kind) {
                        Some(mode) => app.set_mode(mode),
                        None => app.set_tool(Tool::Symbol),
                    }
                    app.active = id.or(app.active);
                    if let Some(id) = id {
                        app.start_rename(Named::Item(id));
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!app.finding(), egui::Button::new("Find symbols…"))
                .on_hover_text("Look through every sheet for shapes that repeat, and choose which to add as counts")
                .clicked()
            {
                app.find_symbols();
            }
            if app.finding() {
                ui.spinner();
            }
            if !app.job.items.is_empty() {
                let all_shown = app.job.items.iter().all(|i| !i.hidden);
                let label = if all_shown { "Hide all" } else { "Show all" };
                if ui
                    .button(label)
                    .on_hover_text("Show or hide every item on the sheets. Hidden items are still counted.")
                    .clicked()
                {
                    let ids: Vec<u64> = app.job.items.iter().map(|i| i.id).collect();
                    for id in ids {
                        app.set_hidden(id, all_shown);
                    }
                }
            }
        });
        ui.add_space(4.0);
        let summary = app.job.summary();
        let unit = app.job.unit;
        let mut acts: Vec<Act> = Vec::new();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for i in 0..app.job.items.len() {
                let (id, name, kind) = {
                    let item = &app.job.items[i];
                    (item.id, item.name.clone(), item.what())
                };
                let total = if kind == Kind::Count {
                    format!("{} ea", summary.count_total(id))
                } else if kind != Kind::Length {
                    let (v, missing) = summary.area_total(id);
                    let text = fmt_quantity(v, unit, kind == Kind::Volume);
                    if missing > 0 {
                        format!("{text} +?")
                    } else {
                        text
                    }
                } else {
                    let (v, missing) = summary.length_total(id);
                    // Runs on sheets without a scale have no real length yet: show them as
                    // drawn rather than as zero.
                    let unscaled: f64 = summary
                        .lengths
                        .iter()
                        .filter(|r| r.item == id && r.length.is_none())
                        .map(|r| r.points / 72.0)
                        .sum();
                    if missing > 0 && v == 0.0 {
                        format!("{unscaled:.2} in on sheet")
                    } else if missing > 0 {
                        format!("{} + {unscaled:.2} in on sheet", fmt_length(v, unit))
                    } else {
                        fmt_length(v, unit)
                    }
                };
                ui.horizontal(|ui| {
                    let mut shown = !app.job.items[i].hidden;
                    if ui
                        .checkbox(&mut shown, "")
                        .on_hover_text("Show on the sheets. A hidden item is still counted.")
                        .changed()
                    {
                        app.set_hidden(id, !shown);
                    }
                    let mut color = app.job.items[i].color;
                    if ui.color_edit_button_srgb(&mut color).changed() {
                        app.job.items[i].color = color;
                        app.dirty = true;
                    }
                    if app.rename.as_ref().is_some_and(|r| r.what == Named::Item(id)) {
                        rename_field(app, ui);
                    } else {
                        let row = ui
                            .selectable_label(app.active == Some(id), &name)
                            .on_hover_text("Double-click to rename");
                        if row.double_clicked() {
                            acts.push(Act::Rename(id));
                        } else if row.clicked() {
                            acts.push(Act::Activate(id));
                        }
                        row.context_menu(|ui| {
                            if ui.button("Rename").clicked() {
                                acts.push(Act::Rename(id));
                            }
                            if ui.button("Delete item").clicked() {
                                acts.push(Act::Delete(id));
                            }
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if app.counting(id) {
                            ui.spinner();
                        }
                        ui.strong(total);
                    });
                });
            }
            if app.job.items.is_empty() {
                ui.label(RichText::new("Nothing yet. Add a count or a length, or choose a tool and click on the sheet.").weak());
            }
            ui.add_space(6.0);
            if let Some(index) = app.active.and_then(|id| app.job.items.iter().position(|i| i.id == id)) {
                ui.separator();
                details(app, ui, index, &summary, &mut acts);
            }
        });
        for act in acts {
            match act {
                Act::Activate(id) => {
                    app.active = Some(id);
                    // Keep the tool usable with the newly active item.
                    let Some(kind) = app.job.item(id).map(|i| i.what()) else {
                        continue;
                    };
                    match (app.mode_for(kind), app.tool) {
                        (None, Tool::Measure | Tool::Trace) => app.set_tool(Tool::Count),
                        (Some(mode), Tool::Trace) if kind == Kind::Length => app.mode = mode,
                        (Some(mode), Tool::Symbol | Tool::Count | Tool::Measure | Tool::Trace) => {
                            app.set_mode(mode)
                        }
                        (Some(mode), _) => app.mode = mode,
                        (None, _) => {}
                    }
                    app.active = Some(id);
                }
                Act::Delete(id) => app.remove_item(id),
                Act::Recount(id) => app.start_count(id),
                Act::Show(id) => app.show_sheet(id),
                Act::Rename(id) => app.start_rename(Named::Item(id)),
                Act::Select(item, run, sheet) => {
                    if app.current != Some(sheet) {
                        app.show_sheet(sheet);
                    }
                    app.selected = Some((item, run));
                }
                Act::RemoveRun(item, run) => {
                    app.selected = Some((item, run));
                    app.delete_selected();
                }
            }
        }
    });
}

fn details(
    app: &mut App,
    ui: &mut egui::Ui,
    index: usize,
    summary: &takeoff::job::Summary,
    acts: &mut Vec<Act>,
) {
    let id = app.job.items[index].id;
    let unit = app.job.unit;
    let mut name = app.job.items[index].name.clone();
    ui.horizontal(|ui| {
        ui.label("Name");
        if ui.text_edit_singleline(&mut name).changed() {
            app.job.items[index].name = name.clone();
            app.dirty = true;
        }
    });
    let sheet_names: Vec<(u64, String)> = app
        .job
        .sheets
        .iter()
        .map(|s| (s.id, s.name.clone()))
        .collect();
    let sheet_name = |id: u64| {
        sheet_names
            .iter()
            .find(|s| s.0 == id)
            .map_or(String::new(), |s| s.1.clone())
    };
    let mut changed = false;
    if let takeoff::job::ItemKind::Count(c) = &mut app.job.items[index].kind {
        match &mut c.symbol {
            Some(s) => {
                ui.label(RichText::new(format!("Symbol picked on {}", sheet_name(s.sheet))).weak());
                ui.horizontal(|ui| {
                    ui.label("Tolerance");
                    changed |= ui
                        .add(egui::DragValue::new(&mut s.tolerance).range(0.1..=3.0).speed(0.02).suffix(" pt"))
                        .on_hover_text("How far a copy's lines may be from the picked symbol's. Raise it if copies are missed; lower it if look-alikes are counted.")
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Copies may be");
                    let text = |r: Rotation| match r {
                        Rotation::Any => "turned any way",
                        Rotation::RightAngles => "turned by 90°",
                        Rotation::None => "upright only",
                    };
                    egui::ComboBox::from_id_salt("rotation")
                        .selected_text(text(s.rotation))
                        .show_ui(ui, |ui| {
                            for r in [Rotation::Any, Rotation::RightAngles, Rotation::None] {
                                changed |=
                                    ui.selectable_value(&mut s.rotation, r, text(r)).changed();
                            }
                        });
                });
                changed |= ui
                    .checkbox(&mut s.mirror, "Also count mirror images")
                    .changed();
                if ui
                    .button("Count again")
                    .on_hover_text(
                        "Search every sheet again. Your added and removed marks are kept.",
                    )
                    .clicked()
                {
                    acts.push(Act::Recount(id));
                }
            }
            None => {
                ui.label(RichText::new("No symbol picked. Choose Pick symbol and drag a box around one, or add marks by hand with Add / remove.").weak());
            }
        }
        ui.add_space(4.0);
        egui::Grid::new("count-rows")
            .striped(true)
            .num_columns(5)
            .show(ui, |ui| {
                for h in ["Sheet", "Found", "Added", "Removed", "Total"] {
                    ui.label(RichText::new(h).small().strong());
                }
                ui.end_row();
                for r in summary.counts.iter().filter(|r| r.item == id) {
                    if ui.link(sheet_name(r.sheet)).clicked() {
                        acts.push(Act::Show(r.sheet));
                    }
                    ui.label(r.found.to_string());
                    ui.label(r.added.to_string());
                    ui.label(r.excluded.to_string());
                    ui.strong(r.total.to_string());
                    ui.end_row();
                }
                ui.strong("All sheets");
                ui.label("");
                ui.label("");
                ui.label("");
                ui.strong(summary.count_total(id).to_string());
                ui.end_row();
            });
    } else if app.job.items[index].what() == Kind::Length {
        egui::Grid::new("length-rows")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                for h in ["Sheet", "Runs", "Length"] {
                    ui.label(RichText::new(h).small().strong());
                }
                ui.end_row();
                for r in summary.lengths.iter().filter(|r| r.item == id) {
                    if ui.link(sheet_name(r.sheet)).clicked() {
                        acts.push(Act::Show(r.sheet));
                    }
                    ui.label(r.runs.to_string());
                    match r.length {
                        Some(v) => ui.strong(fmt_length(v, unit)),
                        None => ui.label(
                            RichText::new(format!("{:.2} in on sheet (no scale)", r.points / 72.0))
                                .color(Color32::from_rgb(200, 120, 0)),
                        ),
                    };
                    ui.end_row();
                }
                let (total, missing) = summary.length_total(id);
                ui.strong("All sheets");
                ui.label("");
                ui.strong(fmt_length(total, unit));
                ui.end_row();
                if missing > 0 {
                    ui.end_row();
                }
            });
        if summary.length_total(id).1 > 0 {
            ui.label(
                RichText::new("Sheets without a scale are not in the total.")
                    .small()
                    .color(Color32::from_rgb(200, 120, 0)),
            );
        }
        measurements(app, ui, index, &sheet_name, acts);
    } else {
        let volume = app.job.items[index].what() == Kind::Volume;
        let amber = Color32::from_rgb(200, 120, 0);
        egui::Grid::new("area-rows")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                for h in ["Sheet", "Shapes", if volume { "Volume" } else { "Area" }] {
                    ui.label(RichText::new(h).small().strong());
                }
                ui.end_row();
                for r in summary.areas.iter().filter(|r| r.item == id) {
                    if ui.link(sheet_name(r.sheet)).clicked() {
                        acts.push(Act::Show(r.sheet));
                    }
                    ui.label(r.shapes.to_string());
                    match r.quantity {
                        Some(v) => ui.strong(fmt_quantity(v, unit, volume)),
                        None if volume => ui.label(RichText::new("no scale").color(amber)),
                        None => ui.label(
                            RichText::new(format!(
                                "{:.2} sq in on sheet (no scale)",
                                r.points2 / 5184.0
                            ))
                            .color(amber),
                        ),
                    };
                    ui.end_row();
                }
                ui.strong("All sheets");
                ui.label("");
                ui.strong(fmt_quantity(summary.area_total(id).0, unit, volume));
                ui.end_row();
            });
        if summary.area_total(id).1 > 0 {
            ui.label(
                RichText::new("Sheets without a scale are not in the total.")
                    .small()
                    .color(amber),
            );
        }
        measurements(app, ui, index, &sheet_name, acts);
    }
    if changed {
        app.dirty = true;
    }
    ui.add_space(8.0);
    if ui.button("Delete item").clicked() {
        acts.push(Act::Delete(id));
    }
}

/// A length item's measurements, each with a name of its own if wanted.
fn measurements(
    app: &mut App,
    ui: &mut egui::Ui,
    index: usize,
    sheet_name: &dyn Fn(u64) -> String,
    acts: &mut Vec<Act>,
) {
    let item = &app.job.items[index];
    let id = item.id;
    // Each run or shape: its id, sheet, name and quantity as shown.
    let runs: Vec<(u64, u64, String, String)> = match &item.kind {
        takeoff::job::ItemKind::Length(l) => l
            .runs
            .iter()
            .map(|r| {
                (
                    r.id,
                    r.sheet,
                    r.name.clone(),
                    app.fmt_points(r.sheet, r.length()),
                )
            })
            .collect(),
        takeoff::job::ItemKind::Area(a) | takeoff::job::ItemKind::Volume(a) => a
            .shapes
            .iter()
            .map(|s| {
                let mut text = app.fmt_shape(s);
                if let Some(d) = &s.depth {
                    text = format!("{text} ({})", d.text);
                }
                (s.id, s.sheet, s.name.clone(), text)
            })
            .collect(),
        takeoff::job::ItemKind::Count(_) => Vec::new(),
    };
    if runs.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(RichText::new("Measurements").small().strong());
    for (run, sheet, name, quantity) in runs {
        ui.push_id(run, |ui| {
            ui.horizontal(|ui| {
                let mut text = name;
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("name (optional)")
                        .desired_width(120.0),
                );
                if field.changed()
                    && let Some(slot) = app.job.measurement_name_mut(id, run)
                {
                    *slot = text.trim_start().to_string();
                    app.dirty = true;
                }
                if field.gained_focus() && app.current == Some(sheet) {
                    app.selected = Some((id, run));
                }
                if ui
                    .selectable_label(app.selected == Some((id, run)), quantity)
                    .on_hover_text(format!("On {}. Click to show it.", sheet_name(sheet)))
                    .clicked()
                {
                    acts.push(Act::Select(id, run, sheet));
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove this measurement")
                    .clicked()
                {
                    acts.push(Act::RemoveRun(id, run));
                }
            });
        });
    }
}

/// A symbol's linework, drawn small.
fn preview(ui: &mut egui::Ui, template: &takeoff::symbol::Template) {
    let side = 56.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::WHITE);
    let (w, h) = (
        template.width.max(0.01) as f32,
        template.height.max(0.01) as f32,
    );
    let scale = ((side - 8.0) / w).min((side - 8.0) / h);
    let origin = rect.center() - egui::vec2(w, h) * scale / 2.0;
    let to = |p: takeoff::Point| origin + egui::vec2(p[0] as f32, p[1] as f32) * scale;
    for s in &template.segments {
        painter.line_segment([to(s[0]), to(s[1])], egui::Stroke::new(1.0, Color32::BLACK));
    }
}

pub fn dialogs(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let Some(mut dialog) = app.dialog.take() else {
        return;
    };
    let mut keep = true;
    match &mut dialog {
        Dialog::Calibrate { a, b, text, scope } => {
            egui::Window::new("Calibrate scale")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("Real distance between the two points:");
                    let field = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("10ft, 25'-6\", 3m")
                            .desired_width(180.0),
                    );
                    if !field.has_focus() && text.is_empty() {
                        field.request_focus();
                    }
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.label(
                        RichText::new(format!("A bare number is in {}.", app.job.unit.name()))
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    ui.label("Apply to");
                    ui.radio_value(scope, Scope::Sheet, "This sheet");
                    ui.radio_value(scope, Scope::File, "Every sheet of this PDF");
                    ui.radio_value(scope, Scope::All, "Every sheet");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if (ui.button("Set scale").clicked() || entered)
                            && app.apply_calibration(*a, *b, text, *scope)
                        {
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            app.calibrate.clear();
                            keep = false;
                        }
                    });
                    if !app.status.is_empty() && keep {
                        ui.label(RichText::new(&app.status).small().weak());
                    }
                });
        }
        Dialog::Found { list } => {
            let mut add = false;
            egui::Window::new("Repeated symbols")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("These shapes repeat on the sheets. Tick the ones to add as counts.");
                    ui.label(
                        RichText::new("Lettering and other repeated linework can show up too: untick what isn't a symbol.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("found").striped(true).num_columns(3).show(ui, |ui| {
                            for f in list.iter_mut() {
                                ui.checkbox(&mut f.add, "");
                                preview(ui, &f.template);
                                ui.vertical(|ui| {
                                    ui.strong(format!("{} found", f.count()));
                                    ui.label(
                                        RichText::new(format!(
                                            "on {} sheet(s), {:.2} x {:.2} in on the sheet",
                                            f.sheets(),
                                            f.template.width / 72.0,
                                            f.template.height / 72.0
                                        ))
                                        .small()
                                        .weak(),
                                    );
                                });
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ticked = list.iter().filter(|f| f.add).count();
                        if ui
                            .add_enabled(ticked > 0, egui::Button::new(format!("Add {ticked} as counts")))
                            .clicked()
                        {
                            add = true;
                        }
                        if ui.button("Tick all").clicked() {
                            list.iter_mut().for_each(|f| f.add = true);
                        }
                        if ui.button("Untick all").clicked() {
                            list.iter_mut().for_each(|f| f.add = false);
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
            if add {
                app.add_found(std::mem::take(list));
                keep = false;
            }
        }
        Dialog::Depth { outline, text } => {
            egui::Window::new("Height or depth")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("Height or depth of this volume:");
                    let field = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("8ft, 6in, 2.5m")
                            .desired_width(180.0),
                    );
                    if !field.has_focus() && !field.lost_focus() {
                        field.request_focus();
                    }
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.label(
                        RichText::new(format!("A bare number is in {}.", app.job.unit.name()))
                            .small()
                            .weak(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if (ui.button("Add volume").clicked() || entered)
                            && app.add_shape(*outline, Some(text))
                        {
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                    if !app.status.is_empty() && keep {
                        ui.label(RichText::new(&app.status).small().weak());
                    }
                });
        }
        Dialog::ConfirmClose => {
            egui::Window::new("Unsaved takeoff")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("Save your changes before closing?");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            keep = false;
                            if save(app) {
                                app.allow_close = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                        if ui.button("Don't save").clicked() {
                            keep = false;
                            app.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
        }
    }
    if keep {
        app.dialog = Some(dialog);
    }
}
