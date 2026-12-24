//! The chrome around the sheet: toolbar, sheet list, the takeoff list and its details, dialogs.

use crate::theme::{ActionUi, Icon, TouchButton};
use std::path::PathBuf;

use egui::{Align, Align2, Color32, Key, Layout, Modifiers, RichText};
use takeoff::{scale::Unit, symbol::Rotation};

use takeoff::job::Kind;

use crate::{
    App, Dialog, Mode, Named, RegionDraw, Scope, ShapeKind, Tool, Totals, ZoneTarget,
    bars::{Bar, Drop, Edge, Spot},
    files::{self, Ask, Then},
    fmt_length, fmt_quantity,
    keys::{self, Action},
};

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
        app.take_in(dropped);
    }
    if app.dialog.is_some()
        || app.browser.is_some()
        || app.choosing.is_some()
        || ui.ctx().egui_wants_keyboard_input()
    {
        return;
    }
    // ---- the keys that can be chosen ----
    let shape = app.mode.shape().unwrap_or(ShapeKind::Polygon);
    let centre = app.view.rect.center();
    for action in app.keys.pressed(ui) {
        // A stray key must not throw away a half-drawn run or polygon.
        let tool = |app: &mut App, tool: Tool| {
            if app.may_switch() {
                app.set_tool(tool);
            }
        };
        let mode = |app: &mut App, mode: Mode| {
            if app.may_switch() {
                app.set_mode(mode);
            }
        };
        match action {
            Action::Save => files::save(app, Then::Nothing),
            Action::Undo => app.undo(),
            Action::Redo => app.redo(),
            Action::Fit => app.view.fit(),
            Action::ZoomIn => app.view.zoom_about(centre, 1.25),
            Action::ZoomOut => app.view.zoom_about(centre, 0.8),
            Action::NextSheet => app.step_sheet(1),
            Action::PrevSheet => app.step_sheet(-1),
            Action::Dark => app.set_dark(!app.dark),
            Action::Hide => {
                if let Some(item) = app.active
                    && let Some(hidden) = app.job.item(item).map(|i| i.hidden)
                {
                    app.set_hidden(item, !hidden);
                }
            }
            Action::Select => tool(app, Tool::Select),
            Action::PickSymbol => tool(app, Tool::Symbol),
            Action::Count => tool(app, Tool::Count),
            Action::Trace => tool(app, Tool::Trace),
            Action::Calibrate => tool(app, Tool::Calibrate),
            Action::Line => mode(app, Mode::Line),
            Action::Area => mode(app, Mode::Area(shape)),
            Action::Volume => mode(app, Mode::Volume(shape)),
            Action::Cutout => mode(app, Mode::Cutout(shape)),
            Action::Regions => {
                if app.may_switch() {
                    app.set_region(app.region);
                }
            }
            // These last while held: the sheet looks at them itself.
            Action::Magnify | Action::Pan | Action::Square | Action::NoSnap => {}
        }
    }
    // ---- the keys that keep their jobs ----
    let pressed = |ui: &mut egui::Ui, k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    if pressed(ui, Key::Escape) {
        if app.offer.is_some() || app.palette.is_some() {
            app.offer = None;
            app.palette = None;
        } else if !app.measure.is_empty() {
            app.measure.clear();
        } else if !app.calibrate.is_empty() {
            app.calibrate.clear();
        } else if app.selected.is_some() || app.selected_region.is_some() {
            app.selected = None;
            app.selected_region = None;
        } else {
            app.set_tool(Tool::Select);
        }
    }
    if pressed(ui, Key::Enter) && app.tool == Tool::Measure {
        app.finish_measure();
    }
    if pressed(ui, Key::Backspace) {
        if app.tool == Tool::Measure && !app.measure.is_empty() {
            app.measure.pop();
        } else {
            app.delete_selected();
        }
    }
    if pressed(ui, Key::Delete) {
        app.delete_selected();
    }
}

/// What a keyboard's held keys and Delete do, as buttons: on a screen that is touched.
fn touch_bar(app: &mut App, ui: &mut egui::Ui) {
    if matches!(app.tool, Tool::Measure | Tool::Calibrate) {
        if app.tool == Tool::Measure {
            // Not "Square": that is a shape, and its button can be in the same row.
            if ui
                .add(TouchButton::new(Icon::Straight, "Straight").selected(app.sticky_square))
                .on_hover_text("Keep measured lines straight across or straight up")
                .clicked()
            {
                app.sticky_square = !app.sticky_square;
            }
        }
        if ui
            .add(TouchButton::new(Icon::NoSnap, "No snap").selected(app.sticky_no_snap))
            .on_hover_text("Place points exactly where touched, not on the nearest line end")
            .clicked()
        {
            app.sticky_no_snap = !app.sticky_no_snap;
        }
    }
    if (app.selected.is_some() || app.selected_region.is_some())
        && ui
            .add(TouchButton::new(Icon::Trash, "Delete"))
            .on_hover_text("Remove the selected measurement or region")
            .clicked()
    {
        app.delete_selected();
    }
}

/// The settings window: the dark sheet, and the key for each thing done from the keyboard.
pub fn settings(app: &mut App, ui: &mut egui::Ui) {
    if !app.settings_open {
        app.choosing = None;
        return;
    }
    if let Some((action, slot)) = app.choosing
        && let Some(chosen) = keys::choose(ui, action)
    {
        app.choosing = None;
        app.keys_note.clear();
        match chosen {
            keys::Chosen::Cancel => {}
            keys::Chosen::Clear => {
                // Clearing is always allowed.
                let _ = app.keys.set(action, slot, None);
            }
            keys::Chosen::Chord(chord) => match app.keys.set(action, slot, Some(chord)) {
                Ok(lost) if lost.is_empty() => {}
                Ok(lost) => {
                    let names: Vec<&str> = lost.iter().map(|a| a.label()).collect();
                    app.keys_note = format!(
                        "{} was the key for \u{201c}{}\u{201d}, which has lost it.",
                        chord.text(),
                        names.join("\u{201d} and \u{201c}")
                    );
                }
                Err(why) => {
                    app.keys_note = why;
                    app.choosing = Some((action, slot));
                }
            },
        }
    }
    let ctx = ui.ctx().clone();
    let mut open = true;
    egui::Window::new("Settings")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(ctx.content_rect().center() - egui::vec2(230.0, 300.0))
        .show(&ctx, |ui| {
            let mut dark = app.dark;
            if ui
                .checkbox(&mut dark, "Dark sheet")
                .on_hover_text("Show drawings as light lines on a dark background.")
                .changed()
            {
                app.set_dark(dark);
            }
            if app.platform.touch {
                ui.separator();
                ui.label(RichText::new("Words").strong());
                ui.horizontal(|ui| {
                    let mut size = app.text_size;
                    for s in crate::TextSize::ALL {
                        ui.selectable_value(&mut size, s, s.label());
                    }
                    if size != app.text_size {
                        app.set_text_size(size);
                    }
                });
                if app.cloud_there {
                    ui.separator();
                    ui.label(RichText::new("Files").strong());
                    ui.horizontal(|ui| {
                        let mut cloud = app.in_cloud;
                        ui.selectable_value(&mut cloud, false, "On this device");
                        ui.selectable_value(&mut cloud, true, "iCloud Drive");
                        if cloud != app.in_cloud {
                            files::keep_in_cloud(app, cloud);
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Where new takeoffs and the drawings added to them are kept. In \
                             iCloud Drive they are on your other devices too. What is \
                             already in the other place stays there: the Files app moves it.",
                        )
                        .small()
                        .weak(),
                    );
                }
                ui.separator();
                ui.label(RichText::new("Pencil and fingers").strong());
                for mode in crate::touch::PencilMode::ALL {
                    ui.radio_value(&mut app.touch.mode, mode, mode.label());
                }
                ui.label(
                    RichText::new(
                        "When the pencil draws, one finger moves the sheet. Two fingers always \
                         move and zoom it. Rest a touch on the sheet to magnify under it, then \
                         slide to aim and lift to place. Squeeze a pencil that can be squeezed \
                         for the tools.",
                    )
                    .small()
                    .weak(),
                );
            }
            // No room for the keys on a narrow screen, and seldom a keyboard to press them.
            if app.compact {
                return;
            }
            ui.separator();
            // The toolbars are only where there is a pointer.
            if !app.platform.touch {
                ui.collapsing("Toolbars", |ui| {
                    ui.label(
                        "Drag a toolbar by the dots at its start to any edge of the window or beside \
                         another, or choose its edge here.",
                    );
                    egui::Grid::new("toolbars").num_columns(2).show(ui, |ui| {
                        for bar in Bar::ALL {
                            let mut shown = app.bars.shown(bar);
                            if ui
                                .add_enabled(
                                    bar.can_hide(),
                                    egui::Checkbox::new(&mut shown, bar.label()),
                                )
                                .on_disabled_hover_text("Settings is on this one, so it stays.")
                                .changed()
                            {
                                app.bars.set_shown(bar, shown);
                            }
                            let now = app.bars.edge(bar);
                            let mut edge = now;
                            egui::ComboBox::from_id_salt(("toolbar-edge", bar.label()))
                                .width(80.0)
                                .selected_text(edge.label())
                                .show_ui(ui, |ui| {
                                    for e in Edge::ALL {
                                        ui.selectable_value(&mut edge, e, e.label());
                                    }
                                });
                            if edge != now {
                                app.bars.put(bar, Drop::NewRow(edge));
                            }
                            ui.end_row();
                        }
                    });
                    ui.checkbox(&mut app.bars.locked, "Lock toolbars")
                        .on_hover_text(
                            "Keep the toolbars where they are, with nothing to drag them by.",
                        );
                    if ui
                        .add_enabled(
                            app.bars != crate::bars::Bars::default(),
                            egui::Button::new("Usual toolbars"),
                        )
                        .on_hover_text("Put every toolbar back where it was at first")
                        .clicked()
                    {
                        app.bars = crate::bars::Bars::default();
                    }
                });
            }
            ui.separator();
            ui.label(RichText::new("Keys").strong());
            ui.label(
                "Click a key, then press the one to use instead. Backspace takes the key away; \
                 Esc leaves it as it was.",
            );
            if !app.keys_note.is_empty() {
                ui.colored_label(Color32::from_rgb(200, 120, 0), &app.keys_note);
            }
            // As much of the list as there is room for below what is above it.
            let room = ctx.content_rect().bottom() - ui.cursor().top() - 70.0;
            egui::ScrollArea::vertical()
                .max_height(room.clamp(120.0, 430.0))
                .show(ui, |ui| {
                    for group in keys::GROUPS {
                        ui.add_space(6.0);
                        ui.label(RichText::new(group).strong());
                        egui::Grid::new(("keys", group))
                            .num_columns(3)
                            .min_col_width(110.0)
                            .striped(true)
                            .show(ui, |ui| {
                                for action in Action::ALL.into_iter().filter(|a| a.group() == group)
                                {
                                    // The same width in every group, so the keys line up.
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(200.0, 20.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.set_min_width(200.0);
                                            ui.label(action.label());
                                        },
                                    );
                                    for (slot, chord) in
                                        app.keys.get(action).into_iter().enumerate()
                                    {
                                        let choosing = app.choosing == Some((action, slot));
                                        let text = if choosing {
                                            "Press a key…".to_string()
                                        } else {
                                            chord.map_or("—".to_string(), |c| c.text())
                                        };
                                        let button = egui::Button::new(text)
                                            .selected(choosing)
                                            .min_size(egui::vec2(110.0, 20.0));
                                        if ui.add(button).clicked() {
                                            app.choosing = (!choosing).then_some((action, slot));
                                            app.keys_note.clear();
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Always").strong());
                    egui::Grid::new("keys-fixed")
                        .num_columns(2)
                        .min_col_width(110.0)
                        .show(ui, |ui| {
                            for (key, what) in [
                                ("Enter", "Finish a run or polygon"),
                                ("Backspace", "Undo the last point"),
                                ("Esc", "Cancel what is being drawn, or deselect"),
                                ("Delete", "Remove the selected measurement or region"),
                                (
                                    "Scroll",
                                    "Zoom; with the magnifier up, magnify more or less",
                                ),
                            ] {
                                ui.label(key);
                                ui.label(what);
                                ui.end_row();
                            }
                        });
                });
            ui.separator();
            if ui
                .add_enabled(
                    app.keys != keys::Keys::default(),
                    crate::theme::ActionButton::new("Usual keys"),
                )
                .on_hover_text("Set every key back to what it was at first")
                .clicked()
            {
                app.keys = keys::Keys::default();
                app.choosing = None;
                app.keys_note.clear();
            }
        });
    if !open {
        app.settings_open = false;
        app.choosing = None;
    }
}

/// Run a panel that changes the job directly (dragged values, typed names, colours, the
/// reporting unit) so that what it changed can be undone.
fn tracked(app: &mut App, ui: &mut egui::Ui, panel: impl FnOnce(&mut App, &mut egui::Ui)) {
    // The job is only copied on frames where something was pressed, released or typed, and
    // not while the sheet is being panned or drawn on (that changes nothing here).
    let touched = !app.view.pressed
        && ui.input(|i| {
            i.pointer.any_down()
                || i.pointer.any_released()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                    )
                })
        });
    // A drag or a key may be changing values as this panel shows them: its quantities are
    // worked out afresh on such frames, not taken from before.
    if touched {
        app.job_changed();
    }
    let before = touched.then(|| app.job.clone());
    let epoch = app.epoch();
    panel(app, ui);
    if before.as_ref().is_some_and(|b| *b != app.job) {
        app.job_changed();
    }
    let held = ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
    app.tweaked(before, epoch, held);
}

/// Adding, opening, saving and exporting: buttons along the toolbar, or under one File menu
/// where room is short.
fn file_buttons(app: &mut App, ui: &mut egui::Ui) {
    if ui.action_button("Add drawings…").clicked() {
        files::ask(app, Ask::AddDrawings);
    }
    if ui.action_button("Open takeoff…").clicked() {
        files::ask(app, Ask::OpenTakeoff);
    }
    if ui
        .action_button("Save")
        .on_hover_text(format!("Save the takeoff{}", app.keys.hint(Action::Save)))
        .clicked()
    {
        files::save(app, Then::Nothing);
    }
    if ui.action_button("Save as…").clicked() {
        files::ask(app, Ask::SaveTakeoff(Then::Nothing));
    }
    ui.action_menu("Export CSV", |ui| {
        if ui
            .action_button("Quantities…")
            .on_hover_text("Every item by sheet with totals, named measurements and quantities by zone, for a spreadsheet")
            .clicked()
        {
            files::ask(app, Ask::ExportCsv);
        }
        if ui
            .action_button("For Accubid…")
            .on_hover_text("A flat list to import into Accubid: one row per item (and zone) with Item, Qty, Unit, Part, Location, Group and Note. Accubid's import asks which column is which. Part is the code you give an item in its details.")
            .clicked()
        {
            files::ask(app, Ask::ExportAccubid);
        }
    });
    if ui
        .action_button("Export marked PDF…")
        .on_hover_text("Write a copy of each drawing with the takeoff drawn on it and a legend of the quantities. The originals are not changed.")
        .clicked()
    {
        files::ask(app, Ask::ExportMarked);
    }
}

/// The toolbar on a screen that is touched: a button for each thing, none of them in a
/// menu, and under the tools a row of what the tool in hand can be told. Where the screen is
/// narrow (a phone, or a slice of a tablet's) each row is one line that slides sideways, and
/// the tools are at the bottom, under the thumb.
fn touch_panel(app: &mut App, ui: &mut egui::Ui) {
    if app.compact {
        let slide = |ui: &mut egui::Ui, id: &str, row: &mut dyn FnMut(&mut egui::Ui)| {
            egui::ScrollArea::horizontal()
                .id_salt(id)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| ui.horizontal(|ui| row(ui)));
        };
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(3.0);
            slide(ui, "actions", &mut |ui| actions_row(app, ui));
            ui.add_space(3.0);
        });
        egui::Panel::bottom("tools").show(ui, |ui| {
            ui.add_space(3.0);
            if has_context(app) {
                slide(ui, "context", &mut |ui| context_row(app, ui));
            }
            slide(ui, "tools", &mut |ui| tools_row(app, ui));
            ui.add_space(3.0);
        });
        return;
    }
    egui::Panel::top("toolbar").show(ui, |ui| {
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| actions_row(app, ui));
        ui.horizontal_wrapped(|ui| tools_row(app, ui));
        if has_context(app) {
            ui.horizontal_wrapped(|ui| context_row(app, ui));
        }
        ui.add_space(3.0);
    });
}

/// Files, undoing, the view and the lists.
fn actions_row(app: &mut App, ui: &mut egui::Ui) {
    if ui
        .add(TouchButton::new(Icon::AddDrawing, "Add drawings"))
        .on_hover_text("Choose PDF drawings to take off")
        .clicked()
    {
        files::ask(app, Ask::AddDrawings);
    }
    if ui
        .add(TouchButton::new(Icon::Folder, "Takeoffs"))
        .on_hover_text("Open another takeoff, or start a new one")
        .clicked()
    {
        files::ask(app, Ask::OpenTakeoff);
    }
    let share = ui
        .add_enabled(
            !app.job.sheets.is_empty(),
            TouchButton::new(Icon::Share, "Share").selected(app.share_open),
        )
        .on_hover_text("Send the quantities or the marked-up drawings somewhere");
    if share.clicked() {
        app.share_open = !app.share_open;
        app.share_from = share.rect;
    }
    ui.separator();
    if ui
        .add_enabled(app.can_undo(), TouchButton::new(Icon::Undo, "Undo"))
        .clicked()
    {
        app.undo();
    }
    if ui
        .add_enabled(app.can_redo(), TouchButton::new(Icon::Redo, "Redo"))
        .clicked()
    {
        app.redo();
    }
    ui.separator();
    if ui
        .add(TouchButton::new(Icon::Fit, "Fit"))
        .on_hover_text("Show the whole sheet")
        .clicked()
    {
        app.view.fit();
    }
    scale_button(app, ui);
    ui.separator();
    let (sheets, list) = (app.show_sheets, app.show_list);
    if ui
        .add(TouchButton::new(Icon::Sheets, "Sheets").selected(app.show_sheets))
        .on_hover_text("Show or put away the list of sheets")
        .clicked()
    {
        app.show_sheets = !app.show_sheets;
    }
    if ui
        .add(TouchButton::new(Icon::List, "List").selected(app.show_list))
        .on_hover_text("Show or put away the takeoff list")
        .clicked()
    {
        app.show_list = !app.show_list;
    }
    // Where the screen is narrow there is room for one of them, over the sheet.
    if app.compact {
        if app.show_sheets && !sheets {
            app.show_list = false;
        } else if app.show_list && !list {
            app.show_sheets = false;
        }
    }
    if ui
        .add(TouchButton::new(Icon::Settings, "Settings").selected(app.settings_open))
        .clicked()
    {
        app.settings_open = !app.settings_open;
    }
    if app.revised() {
        ui.separator();
        ui.checkbox(&mut app.show_changes, "Show changes");
        if app.show_changes
            && let Some(n) = app.changes().map(|d| d.boxes.len())
        {
            ui.label(RichText::new(format!("{n} changed")).weak());
        }
    }
}

/// The tools. Each thing the Measure tool draws is a tool of its own here.
fn tools_row(app: &mut App, ui: &mut egui::Ui) {
    let shape = app.mode.shape().unwrap_or(ShapeKind::Polygon);
    let measures = [
        ("Line", Icon::Measure, Mode::Line),
        ("Area", Icon::Area, Mode::Area(shape)),
        ("Volume", Icon::Volume, Mode::Volume(shape)),
        ("Cut-out", Icon::Cutout, Mode::Cutout(shape)),
    ];
    for tool in Tool::ALL {
        if tool == Tool::Measure {
            for (label, icon, mode) in measures {
                let on = app.tool == Tool::Measure
                    && std::mem::discriminant(&app.mode) == std::mem::discriminant(&mode);
                if ui.add(TouchButton::new(icon, label).selected(on)).clicked()
                    && !on
                    && app.may_switch()
                {
                    app.set_mode(mode);
                }
            }
            continue;
        }
        let on = app.tool == tool;
        let icon = match tool {
            Tool::Select => Icon::Select,
            Tool::Symbol => Icon::Symbol,
            Tool::Count => Icon::Count,
            Tool::Measure => Icon::Measure,
            Tool::Trace => Icon::Trace,
            Tool::Calibrate => Icon::Calibrate,
            Tool::Region => Icon::Region,
        };
        if ui
            .add(TouchButton::new(icon, tool.label()).selected(on))
            .clicked()
            && app.may_switch()
        {
            if tool == Tool::Region {
                app.set_region(app.region);
            } else {
                app.set_tool(tool);
            }
        }
    }
}

/// Whether the tool in hand can be told anything: its row is there only then.
fn has_context(app: &App) -> bool {
    app.selected.is_some()
        || app.selected_region.is_some()
        || matches!(
            app.tool,
            Tool::Measure | Tool::Calibrate | Tool::Region | Tool::Trace
        )
}

/// What the tool in hand can be told: the shape it draws, the kind of region, finishing a
/// run, and what a keyboard's held keys do.
fn context_row(app: &mut App, ui: &mut egui::Ui) {
    let shaped = app.tool == Tool::Measure && app.mode.shape().is_some();
    let drawing = app.tool == Tool::Measure
        && (app.mode == Mode::Line || app.mode.polygon())
        && !app.measure.is_empty();
    if shaped {
        let now = app.mode.shape();
        for shape in ShapeKind::ALL {
            let icon = match shape {
                ShapeKind::Polygon => Icon::Area,
                ShapeKind::Circle => Icon::Circle,
                ShapeKind::Rectangle | ShapeKind::Square => Icon::Rectangle,
            };
            if ui
                .add(TouchButton::new(icon, shape.label()).selected(now == Some(shape)))
                .clicked()
                && now != Some(shape)
                && app.may_switch()
            {
                app.set_mode(match app.mode {
                    Mode::Volume(_) => Mode::Volume(shape),
                    Mode::Cutout(_) => Mode::Cutout(shape),
                    _ => Mode::Area(shape),
                });
            }
        }
        ui.separator();
    }
    if app.tool == Tool::Region {
        for region in RegionDraw::ALL {
            let label = region.label().trim_end_matches('…');
            let icon = match region {
                RegionDraw::Zone => Icon::Region,
                RegionDraw::Exclude => Icon::Exclude,
                RegionDraw::Only => Icon::Only,
            };
            if ui
                .add(TouchButton::new(icon, label).selected(app.region == region))
                .clicked()
                && app.may_switch()
            {
                app.set_region(region);
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                !app.overlapping(),
                TouchButton::new(Icon::Copy, "Find what is drawn twice"),
            )
            .clicked()
        {
            app.find_overlaps();
        }
    }
    if drawing {
        let needed = if app.mode.polygon() { 3 } else { 2 };
        if ui
            .add_enabled(
                app.measure.len() >= needed,
                TouchButton::new(Icon::Check, "Finish"),
            )
            .clicked()
        {
            app.finish_measure();
        }
        if ui.add(TouchButton::new(Icon::Close, "Cancel")).clicked() {
            app.measure.clear();
        }
        if ui.add(TouchButton::new(Icon::Undo, "Undo point")).clicked() {
            app.measure.pop();
        }
    }
    touch_bar(app, ui);
    if app.tool == Tool::Trace {
        ui.checkbox(&mut app.trace_whole_style, "Whole line style on the sheet");
    }
}

/// The sheet's scale, as a button that opens the window it is set in: the toolbar of a
/// screen that is touched has no room for the field and its buttons.
fn scale_button(app: &mut App, ui: &mut egui::Ui) {
    let Some(sheet) = app.current else {
        return;
    };
    let label = app
        .job
        .sheet(sheet)
        .and_then(|s| s.scale.as_ref())
        .map(|s| s.label());
    let text = match &label {
        Some(l) => format!("Scale {l}"),
        None => "No scale".to_string(),
    };
    if ui
        .add(
            TouchButton::new(Icon::Calibrate, text)
                .selected(app.scale_open)
                .warn(label.is_none()),
        )
        .on_hover_text("Set this sheet's scale, and the unit quantities are reported in")
        .clicked()
    {
        app.scale_open = !app.scale_open;
    }
}

/// The window the scale is set in, on a screen that is touched.
pub fn scale_window(app: &mut App, ui: &mut egui::Ui) {
    if !app.scale_open || app.current.is_none() {
        app.scale_open &= app.current.is_some();
        return;
    }
    let ctx = ui.ctx().clone();
    let mut open = true;
    let width = (ctx.content_rect().width() - 40.0).clamp(260.0, 460.0);
    egui::Window::new("Scale")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_TOP, [0.0, 150.0])
        .show(&ctx, |ui| {
            ui.set_width(width);
            tracked(app, ui, |app, ui| {
                ui.horizontal_wrapped(|ui| scale_controls(app, ui));
                ui.label(
                    RichText::new(
                        "Type what the sheet says, such as 1/8in=1ft or 1:100. Where it says                          nothing, choose Calibrate and touch the two ends of a known length.",
                    )
                    .small()
                    .weak(),
                );
            });
        });
    if !open {
        app.scale_open = false;
    }
}

/// What can be shared, on a screen that is touched: each with what it is, since there is no
/// pointer to rest on a button and be told.
pub fn share_window(app: &mut App, ui: &mut egui::Ui) {
    if !app.share_open {
        return;
    }
    let ctx = ui.ctx().clone();
    let mut open = true;
    let mut chosen = None;
    let width = (ctx.content_rect().width() - 40.0).clamp(260.0, 440.0);
    egui::Window::new("Share")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(&ctx, |ui| {
            ui.set_width(width);
            ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
            for (label, what, ask) in [
                (
                    "Quantities",
                    "A CSV for a spreadsheet: every item by sheet with totals, named                      measurements, and quantities by zone.",
                    Ask::ExportCsv,
                ),
                (
                    "For Accubid",
                    "A CSV to import into Accubid: one row per item with Item, Qty, Unit,                      Part, Location, Group and Note.",
                    Ask::ExportAccubid,
                ),
                (
                    "Marked-up drawings",
                    "A copy of each drawing with the takeoff drawn on it and a legend of the                      quantities. The originals are not changed.",
                    Ask::ExportMarked,
                ),
            ] {
                if ui
                    .add_sized([width, 44.0], egui::Button::new(label))
                    .clicked()
                {
                    chosen = Some(ask);
                }
                ui.label(RichText::new(what).small().weak());
                ui.add_space(6.0);
            }
            });
        });
    if let Some(ask) = chosen {
        app.share_open = false;
        if app.system.is_some() {
            files::share(app, &ask);
        } else {
            // No sheet of the system's to hand it to: it is written into the app's folder.
            files::ask(app, ask);
        }
    } else if !open {
        app.share_open = false;
    }
}

/// An item's colour, as a small square beside its name.
fn swatch(ui: &mut egui::Ui, color: [u8; 3]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0, Color32::from_rgb(color[0], color[1], color[2]));
}

/// The items, to choose one to work on: each with its colour and its quantity. Only those
/// of `kind`, if one is given. The one chosen.
fn item_picker(app: &mut App, ui: &mut egui::Ui, kind: Option<Kind>) -> Option<u64> {
    let totals = app.totals();
    let unit = app.job.unit;
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for item in &app.job.items {
                let what = item.what();
                if kind.is_some_and(|k| k != what) {
                    continue;
                }
                ui.horizontal(|ui| {
                    swatch(ui, item.color);
                    if ui
                        .selectable_label(app.active == Some(item.id), &item.name)
                        .clicked()
                    {
                        chosen = Some(item.id);
                    }
                    ui.label(
                        RichText::new(quantity_text(&totals, unit, item.id, what, None)).weak(),
                    );
                });
            }
        });
    chosen
}

/// What is shown over the sheet: the item being worked on while the list is put away, the
/// question a tap on another item's count asks, and the tools beside a squeezed pencil.
pub fn over_sheet(app: &mut App, ui: &mut egui::Ui) {
    if app.dialog.is_some() || app.browser.is_some() {
        app.offer = None;
        app.palette = None;
        return;
    }
    working_on(app, ui);
    offer(app, ui);
    palette(app, ui);
}

/// The item being worked on, in a corner of the sheet while the list is put away: pressed,
/// it is the items to choose another from.
fn working_on(app: &mut App, ui: &mut egui::Ui) {
    if app.show_list || app.current.is_none() || app.job.items.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    let totals = app.totals();
    let active = app.active.and_then(|id| app.job.item(id)).map(|i| {
        let total = quantity_text(&totals, app.job.unit, i.id, i.what(), None);
        (i.color, format!("{}  ·  {total}", i.name))
    });
    let mut chosen = None;
    egui::Area::new(egui::Id::new("working-on"))
        .order(egui::Order::Middle)
        .movable(false)
        .sense(egui::Sense::click())
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(app.view.rect.right_top() + egui::vec2(-10.0, 10.0))
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let text = match &active {
                            Some((color, text)) => {
                                swatch(ui, *color);
                                text.clone()
                            }
                            None => "No item chosen".to_string(),
                        };
                        ui.menu_button(text, |ui| {
                            if let Some(id) = item_picker(app, ui, None) {
                                chosen = Some(id);
                                ui.close();
                            }
                        })
                        .response
                        .on_hover_text("The item being worked on. Press to choose another.");
                    });
                });
        });
    if let Some(id) = chosen {
        app.activate(id);
    }
}

/// A tap with Add / remove on another item's count: go on with that item, add to the one in
/// hand all the same, or choose another.
fn offer(app: &mut App, ui: &mut egui::Ui) {
    let Some(o) = app.offer else {
        return;
    };
    let names = |id: Option<u64>| {
        id.and_then(|id| app.job.item(id))
            .map(|i| (i.color, i.name.clone()))
    };
    let (Some((color, theirs)), Some((_, ours))) = (names(Some(o.item)), names(app.active)) else {
        app.offer = None;
        return;
    };
    if app.tool != Tool::Count || app.current != Some(o.sheet) {
        app.offer = None;
        return;
    }
    enum Chosen {
        Theirs,
        Ours,
        Other(u64),
    }
    let mut chosen = None;
    let ctx = ui.ctx().clone();
    egui::Area::new(egui::Id::new("offer"))
        .order(egui::Order::Foreground)
        .movable(false)
        .sense(egui::Sense::click())
        .fixed_pos(o.pos + egui::vec2(14.0, 14.0))
        .constrain_to(ctx.content_rect())
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    swatch(ui, color);
                    ui.label(RichText::new(format!("This is counted as {theirs}.")).strong());
                });
                if ui.button(format!("Switch to {theirs}")).clicked() {
                    chosen = Some(Chosen::Theirs);
                }
                if ui.button(format!("Add to {ours} here")).clicked() {
                    chosen = Some(Chosen::Ours);
                }
                ui.menu_button("Count another item", |ui| {
                    if let Some(id) = item_picker(app, ui, Some(Kind::Count)) {
                        chosen = Some(Chosen::Other(id));
                        ui.close();
                    }
                });
            });
        });
    let Some(chosen) = chosen else {
        return;
    };
    app.offer = None;
    match chosen {
        Chosen::Ours => app.click_count(o.at),
        Chosen::Theirs | Chosen::Other(_) => {
            let id = match chosen {
                Chosen::Other(id) => id,
                _ => o.item,
            };
            app.activate(id);
            if let Some(name) = app.job.item(id).map(|i| i.name.clone()) {
                app.status = format!("{name}. Tap to add to its count or take away.");
            }
        }
    }
}

/// The tools, beside the pencil that was squeezed. Choosing one puts them away.
fn palette(app: &mut App, ui: &mut egui::Ui) {
    let Some(at) = app.palette else {
        return;
    };
    let before = (app.tool, std::mem::discriminant(&app.mode), app.region);
    let ctx = ui.ctx().clone();
    egui::Area::new(egui::Id::new("pencil-tools"))
        .order(egui::Order::Foreground)
        .movable(false)
        .sense(egui::Sense::click())
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(at - egui::vec2(0.0, 24.0))
        .constrain_to(ctx.content_rect())
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(400.0);
                ui.horizontal_wrapped(|ui| tools_row(app, ui));
            });
        });
    if before != (app.tool, std::mem::discriminant(&app.mode), app.region) {
        app.palette = None;
    }
}

/// The toolbar where the screen is touched. With a pointer it is the toolbars, in `dock`.
pub fn top(app: &mut App, ui: &mut egui::Ui) {
    tracked(app, ui, touch_panel);
}

/// The toolbars along one edge of the window.
pub fn dock(app: &mut App, ui: &mut egui::Ui, edge: Edge) {
    if edge == Edge::Top {
        // The first drawn each frame: where they were last frame is forgotten.
        app.bar_move.spots.clear();
        app.bar_move.docks.clear();
    }
    let rows = app.bars.rows(edge);
    // A screen that is touched has rows of its own, in `top`.
    if rows.is_empty() || app.platform.touch {
        return;
    }
    tracked(app, ui, |app, ui| {
        let id = format!("toolbar-{}", edge.name());
        let panel = match edge {
            Edge::Top => egui::Panel::top(id),
            Edge::Bottom => egui::Panel::bottom(id),
            // As wide as what is on them.
            Edge::Left => egui::Panel::left(id)
                .resizable(false)
                .min_size(0.0)
                .default_size(0.0),
            Edge::Right => egui::Panel::right(id)
                .resizable(false)
                .min_size(0.0)
                .default_size(0.0),
        };
        let shown = panel.show(ui, |ui| {
            if edge.across() {
                ui.add_space(3.0);
                for row in &rows {
                    ui.horizontal_wrapped(|ui| {
                        for (i, bar) in row.iter().enumerate() {
                            bar_ui(app, ui, *bar, edge, i == 0);
                        }
                    });
                }
                ui.add_space(3.0);
            } else {
                ui.horizontal_top(|ui| {
                    for row in &rows {
                        ui.vertical(|ui| {
                            ui.add_space(3.0);
                            for (i, bar) in row.iter().enumerate() {
                                bar_ui(app, ui, *bar, edge, i == 0);
                            }
                        });
                    }
                });
            }
        });
        app.bar_move.docks.push((edge, shown.response.rect));
    });
}

/// One toolbar: what it is dragged by, then its buttons.
fn bar_ui(app: &mut App, ui: &mut egui::Ui, bar: Bar, edge: Edge, first: bool) {
    let across = edge.across();
    let rect = if across {
        let grip = bar_start(app, ui, bar, across, first);
        bar_body(app, ui, bar);
        let end = ui.cursor().min;
        // Up to where the next begins; to the end of the line, when it has wrapped onto another.
        let right = if end.y < grip.bottom() {
            end.x - ui.spacing().item_spacing.x
        } else {
            ui.max_rect().right()
        };
        egui::Rect::from_min_max(grip.min, egui::pos2(right.max(grip.right()), grip.bottom()))
    } else {
        ui.vertical(|ui| {
            bar_start(app, ui, bar, across, first);
            bar_body(app, ui, bar);
        })
        .response
        .rect
    };
    app.bar_move.spots.push(Spot { bar, edge, rect });
}

/// The dots a toolbar is dragged by, or a line between it and the one before where they
/// are locked.
fn bar_start(app: &mut App, ui: &mut egui::Ui, bar: Bar, across: bool, first: bool) -> egui::Rect {
    if app.bars.locked {
        if !first {
            ui.separator();
        }
        return egui::Rect::from_min_size(ui.cursor().min, egui::vec2(0.0, 24.0));
    }
    // The dots go to the next line with the toolbar they belong to, not left at a line's end.
    if across && !first && ui.available_size_before_wrap().x < 120.0 {
        ui.end_row();
    }
    // As tall as a button, so a line is as high whichever toolbar begins it.
    let button = if crate::theme::desktop(ui.ctx()) {
        32.0
    } else {
        let text = ui.text_style_height(&egui::TextStyle::Button);
        (text + 2.0 * ui.spacing().button_padding.y).max(ui.spacing().interact_size.y)
    };
    let size = if across {
        egui::vec2(10.0, button)
    } else {
        egui::vec2(button, 10.0)
    };
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let label = format!("Move the {} toolbar", bar.label());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let held = app.bar_move.bar == Some(bar);
    let colour = if held || response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    for i in 0..2 {
        for j in 0..3 {
            let (a, b) = (i as f32 * 4.0 - 2.0, j as f32 * 5.0 - 5.0);
            let offset = if across {
                egui::vec2(a, b)
            } else {
                egui::vec2(b, a)
            };
            ui.painter()
                .circle_filled(rect.center() + offset, 1.2, colour);
        }
    }
    if response.drag_started() {
        app.bar_move.bar = Some(bar);
    }
    response.context_menu(|ui| {
        let now = app.bars.edge(bar);
        for edge in Edge::ALL {
            if ui.radio(now == edge, edge.label()).clicked() {
                if now != edge {
                    app.bars.put(bar, Drop::NewRow(edge));
                }
                ui.close();
            }
        }
        ui.separator();
        if bar.can_hide()
            && ui
                .button("Put away")
                .on_hover_text("Bring it back in Settings, under Toolbars")
                .clicked()
        {
            app.bars.set_shown(bar, false);
            ui.close();
        }
        if ui
            .button("Lock toolbars")
            .on_hover_text(
                "Keep the toolbars where they are and hide these dots. Unlock them in Settings.",
            )
            .clicked()
        {
            app.bars.locked = true;
            ui.close();
        }
        if ui.button("Customize…").clicked() {
            app.settings_open = true;
            ui.close();
        }
    });
    if app.bar_move.bar.is_none() {
        response
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text(format!(
                "Drag to move the {} toolbar to any edge of the window, or beside another. Right-click for more.",
                bar.label()
            ));
    }
    rect
}

/// While a toolbar is dragged: show where it would go, and put it there when it is let go.
pub fn moving_bar(app: &mut App, ui: &mut egui::Ui) {
    let Some(bar) = app.bar_move.bar else {
        return;
    };
    let ctx = ui.ctx().clone();
    let (down, pos, esc) = ctx.input(|i| {
        (
            i.pointer.any_down(),
            i.pointer.latest_pos(),
            i.key_pressed(Key::Escape),
        )
    });
    if esc {
        app.bar_move.bar = None;
        return;
    }
    let drop = pos.and_then(|pos| app.bar_move.drop_at(bar, pos));
    if !down {
        app.bar_move.bar = None;
        if let Some((drop, _)) = drop {
            app.bars.put(bar, drop);
        }
        return;
    }
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("moving-toolbar"),
    ));
    let accent = ctx.global_style().visuals.selection.bg_fill;
    if let Some((_, mark)) = drop {
        painter.rect_filled(mark, 2.0, accent);
    }
    if let Some(pos) = pos {
        let text = painter.layout_no_wrap(
            format!("{} toolbar", bar.label()),
            egui::FontId::proportional(13.0),
            Color32::WHITE,
        );
        let at = pos + egui::vec2(14.0, 14.0);
        let back = egui::Rect::from_min_size(at, text.size()).expand2(egui::vec2(6.0, 3.0));
        painter.rect_filled(back, 4.0, accent.gamma_multiply(0.9));
        painter.galley(at, text, Color32::WHITE);
    }
}

fn bar_body(app: &mut App, ui: &mut egui::Ui, bar: Bar) {
    match bar {
        Bar::File => {
            crate::theme::brand(ui);
            file_buttons(app, ui);
        }
        Bar::Edit => {
            if ui
                .add_enabled(app.can_undo(), crate::theme::ActionButton::new("Undo"))
                .on_hover_text(format!("Undo{}", app.keys.hint(Action::Undo)))
                .clicked()
            {
                app.undo();
            }
            if ui
                .add_enabled(app.can_redo(), crate::theme::ActionButton::new("Redo"))
                .on_hover_text(format!("Redo{}", app.keys.hint(Action::Redo)))
                .clicked()
            {
                app.redo();
            }
        }
        Bar::View => view_bar(app, ui),
        Bar::Tools => tools_bar(app, ui),
        Bar::Scale => scale_controls(app, ui),
    }
}

fn view_bar(app: &mut App, ui: &mut egui::Ui) {
    if ui
        .action_button("Fit")
        .on_hover_text(format!(
            "Show the whole sheet{}",
            app.keys.hint(Action::Fit)
        ))
        .clicked()
    {
        app.view.fit();
    }
    let mut dark = app.dark;
    if ui
        .checkbox(&mut dark, "Dark sheet")
        .on_hover_text(format!("Show the drawing as light lines on a dark background{}. Colours keep their hue. Only the view changes, not the PDF.", app.keys.hint(Action::Dark)))
        .changed()
    {
        app.set_dark(dark);
    }
    if ui
        .action_selected(app.settings_open, "Settings")
        .on_hover_text("The keys for the tools and the view, where the toolbars are, and how sheets are shown.")
        .clicked()
    {
        app.settings_open = !app.settings_open;
    }
    if app.platform.claude {
        ui.separator();
    }
    if app.platform.claude
        && ui
            .action_selected(app.ai.open, "Claude")
            .on_hover_text("Have Claude Code work on this takeoff from a window of its own: find symbols, measure conduit, set scales, mark what is outside the cut lines.")
            .clicked()
    {
        app.ai.open = !app.ai.open;
        // The sheet has more or less room now.
        app.view.fit();
    }
    if app.revised() {
        ui.separator();
        ui.checkbox(&mut app.show_changes, "Show changes")
            .on_hover_text("Draw what this revision changed: green added, red removed, orange boxes around each change.");
        if app.show_changes
            && let Some(n) = app.changes().map(|d| d.boxes.len())
        {
            ui.label(RichText::new(format!("{n} changed")).weak());
        }
    }
}

fn tools_bar(app: &mut App, ui: &mut egui::Ui) {
    for tool in Tool::ALL {
        if tool == Tool::Measure {
            measure_menu(app, ui);
            continue;
        }
        if tool == Tool::Region {
            region_menu(app, ui);
            continue;
        }
        if ui
            .action_selected(app.tool == tool, tool.label())
            .on_hover_text(format!("{}{}", tool.hint(), app.keys.hint(tool.action())))
            .clicked()
            && app.may_switch()
        {
            app.set_tool(tool);
        }
    }
    if app.tool == Tool::Measure
        && (app.mode == Mode::Line || app.mode.polygon())
        && !app.measure.is_empty()
    {
        let needed = if app.mode.polygon() { 3 } else { 2 };
        if ui
            .add_enabled(
                app.measure.len() >= needed,
                crate::theme::ActionButton::new("Finish"),
            )
            .on_hover_text("Add what is drawn so far (Enter)")
            .clicked()
        {
            app.finish_measure();
        }
        if ui
            .action_button("Cancel")
            .on_hover_text("Discard this run (Esc)")
            .clicked()
        {
            app.measure.clear();
        }
    }
    if app.tool == Tool::Trace {
        ui.checkbox(&mut app.trace_whole_style, "Whole line style on the sheet");
    }
}

/// The Measure tool's entry in the toolbar: a menu of what to measure.
fn measure_menu(app: &mut App, ui: &mut egui::Ui) {
    let mut pick = None;
    crate::theme::menu(
        ui,
        &format!("{} ⏷", app.mode.label()),
        app.tool == Tool::Measure,
        |ui| {
            if ui
                .action_button("Line")
                .on_hover_text(format!(
                    "A run, clicked along: a length{}",
                    app.keys.hint(Action::Line)
                ))
                .clicked()
            {
                pick = Some(Mode::Line);
            }
            // Keys: A area, O volume, X cut-out, each with the shape used last.
            ui.action_menu("Area", |ui| {
                for shape in ShapeKind::ALL {
                    if ui.action_button(shape.label()).clicked() {
                        pick = Some(Mode::Area(shape));
                    }
                }
            });
            ui.action_menu("Volume", |ui| {
                for shape in ShapeKind::ALL {
                    if ui
                        .action_button(shape.label())
                        .on_hover_text("Draw the shape, then type its height or depth")
                        .clicked()
                    {
                        pick = Some(Mode::Volume(shape));
                    }
                }
            });
            ui.action_menu("Cut-out", |ui| {
                for shape in ShapeKind::ALL {
                    if ui
                        .action_button(shape.label())
                        .on_hover_text("Draw an opening inside an area or volume: it is taken off")
                        .clicked()
                    {
                        pick = Some(Mode::Cutout(shape));
                    }
                }
            });
        },
    );
    if let Some(mode) = pick
        && app.may_switch()
    {
        app.set_mode(mode);
    }
}

/// The Regions tool's entry in the toolbar: a menu of what a dragged box becomes.
fn region_menu(app: &mut App, ui: &mut egui::Ui) {
    let mut pick = None;
    // Name the kind of box a drag makes while the tool is on.
    let label = if app.tool == Tool::Region {
        let kind = app.region.label().trim_end_matches('…').to_lowercase();
        format!("Regions: {kind} ⏷")
    } else {
        "Regions ⏷".to_string()
    };
    crate::theme::menu(ui, &label, app.tool == Tool::Region, |ui| {
        for region in RegionDraw::ALL {
            if ui
                .action_button(region.label())
                .on_hover_text(region.hint())
                .clicked()
            {
                pick = Some(region);
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                !app.overlapping(),
                crate::theme::ActionButton::new("Find what is drawn twice…"),
            )
            .on_hover_text(
                "Compare the sheets by their column lines and offer the parts that two sheets both show as \"Don't count here\" boxes",
            )
            .clicked()
        {
            app.find_overlaps();
        }
    });
    if let Some(region) = pick
        && app.may_switch()
    {
        app.set_region(region);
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
    // With a dialog open, Enter is the dialog's.
    let entered =
        app.dialog.is_none() && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let text = app.scale_text.clone();
    let typed = !text.trim().is_empty();
    let first = "Type a scale first, such as 1/8in=1ft or 1:100";
    if (ui
        .add_enabled(typed, crate::theme::ActionButton::new("Set"))
        .on_hover_text("Set this sheet's scale")
        .on_disabled_hover_text(first)
        .clicked()
        || entered)
        && typed
    {
        app.set_scale(&text, Scope::Sheet);
    }
    if ui
        .add_enabled(typed, crate::theme::ActionButton::new("Set all sheets"))
        .on_hover_text("Set this scale on every sheet")
        .on_disabled_hover_text(first)
        .clicked()
    {
        app.set_scale(&text, Scope::All);
    }
    match label {
        Some(l) => {
            ui.label(RichText::new(l).weak());
        }
        None => {
            // What the sheet itself says its scale is, one click away.
            let notes = app.page().map(|l| l.scales.clone()).unwrap_or_default();
            for note in notes.iter().take(2) {
                if ui
                    .action_button(format!("Use {note}"))
                    .on_hover_text("This scale is written on the sheet. Check it is the one for the drawing you are measuring.")
                    .clicked()
                {
                    app.set_scale(note, Scope::Sheet);
                }
            }
            let amber = Color32::from_rgb(200, 120, 0);
            if notes.is_empty() {
                ui.label(RichText::new("no scale").color(amber)).on_hover_text(
                    "Lengths show as inches on the sheet until a scale is set: type one, or use Calibrate.",
                );
            } else {
                ui.label(RichText::new("no scale").color(amber));
            }
        }
    };
    ui.separator();
    ui.label("Report in");
    let before = app.job.unit;
    let units = [Unit::Ft, Unit::In, Unit::M, Unit::Mm];
    if app.platform.touch {
        for unit in units {
            ui.selectable_value(&mut app.job.unit, unit, unit.name());
        }
    } else {
        egui::ComboBox::from_id_salt("unit")
            .width(50.0)
            .selected_text(app.job.unit.name())
            .show_ui(ui, |ui| {
                for unit in units {
                    ui.selectable_value(&mut app.job.unit, unit, unit.name());
                }
            });
    }
    if app.job.unit != before {
        app.dirty = true;
    }
}

/// Keep everything clear of the edges of the screen that the system draws over: an iPad's
/// status bar at the top and its home indicator at the bottom. The window is given the
/// whole screen to lay out, so each such edge is filled with an empty strip first.
pub fn edges(ui: &mut egui::Ui) {
    let edges = ui.ctx().input(|i| i.safe_area_insets()).0;
    let fill = egui::Frame::NONE.fill(ui.visuals().panel_fill);
    let strip = |panel: egui::Panel, size: f32, ui: &mut egui::Ui| {
        if size > 0.0 {
            panel
                .exact_size(size)
                .resizable(false)
                .show_separator_line(false)
                .frame(fill)
                .show(ui, |_| {});
        }
    };
    strip(egui::Panel::top("edge-top"), edges.top, ui);
    strip(egui::Panel::bottom("edge-bottom"), edges.bottom, ui);
    strip(egui::Panel::left("edge-left"), edges.left, ui);
    strip(egui::Panel::right("edge-right"), edges.right, ui);
}

pub fn status(app: &mut App, ui: &mut egui::Ui) {
    egui::Panel::bottom("status").show(ui, |ui| {
        // The zoom and the pointer's place first, from the right, so a long message is cut
        // short to the room that is left instead of pushing them off a narrow window.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(format!("{:.0}%", app.view.zoom * 100.0));
            if let Some(h) = app.view.hover {
                ui.label(format!(
                    "{:.2}, {:.2} in",
                    h.point[0] / 72.0,
                    h.point[1] / 72.0
                ));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if app.busy() {
                    ui.spinner();
                }
                ui.add(egui::Label::new(&app.status).truncate())
                    .on_hover_text(&app.status);
            });
        });
    });
}

/// What a sheet's row offers.
#[derive(Clone, Copy)]
enum SheetAct {
    Rename,
    Zone,
    Revise,
    Remove,
}

pub fn sheets(app: &mut App, ui: &mut egui::Ui) {
    if !app.show_sheets {
        return;
    }
    let touch = app.platform.touch;
    let panel = if app.compact {
        // Over the lower half of a narrow screen, with the sheet still in sight above.
        let half = (ui.ctx().content_rect().height() * 0.45).max(200.0);
        egui::Panel::bottom("sheets-under")
            .exact_size(half)
            .resizable(false)
    } else {
        egui::Panel::left("sheets").default_size(if touch { 230.0 } else { 190.0 })
    };
    panel
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.strong(format!("Sheets ({})", app.job.sheets.len()));
            if !app.job.sheets.is_empty() {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!app.naming(), crate::theme::ActionButton::new("Name from title blocks"))
                        .on_hover_text("Read the sheet number from each sheet's title block and offer it as the sheet's name")
                        .clicked()
                    {
                        app.name_sheets();
                    }
                    if app.naming() {
                        ui.spinner();
                    }
                });
            }
            ui.separator();
            let mut show = None;
            let mut remove = None;
            let mut rename = None;
            let mut zone = None;
            let mut revise = None;
            let rows: Vec<(u64, String, String)> = app
                .job
                .sheets
                .iter()
                .map(|s| {
                    let mut note = s
                        .scale
                        .as_ref()
                        .map_or_else(|| "no scale".to_string(), |x| x.label());
                    if !s.zone.is_empty() {
                        note = format!("{note} · {}", s.zone);
                    }
                    if s.previous.is_some() {
                        note = format!("{note} · revised");
                    }
                    (s.id, s.name.clone(), note)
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
                            let mut picked = None;
                            let mut menu = |ui: &mut egui::Ui| {
                                for (label, act) in [
                                    ("Rename", SheetAct::Rename),
                                    ("Set zone…", SheetAct::Zone),
                                    ("Replace with revision…", SheetAct::Revise),
                                    ("Remove sheet", SheetAct::Remove),
                                ] {
                                    if ui.action_button(label).clicked() {
                                        picked = Some(act);
                                    }
                                }
                            };
                            let on = app.current == Some(id);
                            if touch {
                                // No right button and no pointer to rest: what can be done
                                // with a sheet is behind a button on its row.
                                ui.horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.menu_button("•••", &mut menu);
                                        ui.with_layout(
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(egui::Button::selectable(on, &name).truncate())
                                                    .clicked()
                                                {
                                                    show = Some(id);
                                                }
                                            },
                                        );
                                    });
                                });
                            } else {
                                let row = ui.selectable_label(on, &name).on_hover_text(
                                    "Double-click to rename. Right-click for zone, revision and remove.",
                                );
                                if row.double_clicked() {
                                    rename = Some(id);
                                } else if row.clicked() {
                                    show = Some(id);
                                }
                                row.context_menu(menu);
                            }
                            match picked {
                                Some(SheetAct::Rename) => rename = Some(id),
                                Some(SheetAct::Zone) => zone = Some(id),
                                Some(SheetAct::Revise) => revise = Some(id),
                                Some(SheetAct::Remove) => remove = Some(id),
                                None => {}
                            }
                        }
                        ui.label(RichText::new(format!("   {scale}")).small().weak());
                    }
                });
            if let Some(id) = show
                && app.may_switch()
            {
                app.show_sheet(id);
            }
            if let Some(id) = rename {
                app.start_rename(Named::Sheet(id));
            }
            if let Some(id) = zone {
                let text = app.job.sheet(id).map_or(String::new(), |s| s.zone.clone());
                // The dialog shows the status as what went wrong, so it starts clear.
                app.status.clear();
                app.dialog = Some(Dialog::Zone {
                    target: ZoneTarget::Sheet(id),
                    text,
                });
            }
            if let Some(id) = revise {
                files::ask(app, Ask::Revision(id));
            }
            if let Some(id) = remove {
                let name = app.job.sheet(id).map(|s| s.name.clone());
                let removed = app.edit(|job| {
                    job.remove_sheet(id);
                    Ok(())
                });
                if let (Some(()), Some(name)) = (removed, name) {
                    app.say(format!(
                        "Removed {name} and what was taken off on it. {}",
                        app.keys.undo_hint()
                    ));
                }
                app.pages.remove(&id);
                app.close_unused_docs();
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
    /// Put an item in a group; an empty name is no group.
    Group(u64, String),
}

pub fn items(app: &mut App, ui: &mut egui::Ui) {
    if !app.show_list {
        return;
    }
    if app.compact {
        let half = (ui.ctx().content_rect().height() * 0.5).max(200.0);
        egui::Panel::bottom("items-under")
            .exact_size(half)
            .resizable(false)
            .show(ui, |ui| tracked(app, ui, items_body));
        return;
    }
    if !app.list.popped || !app.platform.popout {
        egui::Panel::right("items")
            .default_size(300.0)
            .show(ui, |ui| tracked(app, ui, items_body));
        return;
    }
    // In a window of its own, to put on another screen or beside the sheet.
    let ctx = ui.ctx().clone();
    let window = egui::ViewportBuilder::default()
        .with_title("Takeoff — StubUp")
        .with_inner_size([380.0, 720.0])
        .with_min_inner_size([280.0, 300.0]);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("takeoff-list"),
        window,
        |ui, class| {
            if class == egui::ViewportClass::EmbeddedWindow {
                // Where a second window can't be opened it floats inside this one.
                tracked(app, ui, items_body);
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| tracked(app, ui, items_body));
            // Closing the window puts the list back at the side.
            if ui.input(|i| i.viewport().close_requested()) {
                app.list.popped = false;
                app.view.fit();
            }
        },
    );
}

/// An item's quantity for its row: over all sheets, or on one sheet.
fn quantity_text(totals: &Totals, unit: Unit, id: u64, kind: Kind, sheet: Option<u64>) -> String {
    if let Some(sheet) = sheet {
        return match kind {
            Kind::Count => {
                format!("{} ea", totals.count(id, sheet).map_or(0, |r| r.total))
            }
            Kind::Length => match totals.length(id, sheet) {
                Some(r) => match r.length {
                    Some(v) => fmt_length(v, unit),
                    None => format!("{:.2} in on sheet", r.points / 72.0),
                },
                None => fmt_length(0.0, unit),
            },
            Kind::Area | Kind::Volume => match totals.area(id, sheet).and_then(|r| r.quantity) {
                Some(v) => fmt_quantity(v, unit, kind == Kind::Volume),
                None => "no scale".to_string(),
            },
        };
    }
    if kind == Kind::Count {
        format!("{} ea", totals.count_total(id))
    } else if kind != Kind::Length {
        let (v, missing) = totals.area_total(id);
        let text = fmt_quantity(v, unit, kind == Kind::Volume);
        if missing > 0 {
            format!("{text} +?")
        } else {
            text
        }
    } else {
        let (v, missing) = totals.length_total(id);
        // Runs on sheets without a scale have no real length yet: show them as
        // drawn rather than as zero.
        let unscaled: f64 = totals
            .length_rows(id)
            .filter(|r| r.length.is_none())
            .map(|r| r.points / 72.0)
            .sum();
        if missing > 0 && v == 0.0 {
            format!("{unscaled:.2} in on sheet")
        } else if missing > 0 {
            format!("{} + {unscaled:.2} in on sheet", fmt_length(v, unit))
        } else {
            fmt_length(v, unit)
        }
    }
}

/// A part of the takeoff list under one heading.
struct Section {
    /// The heading; none for a list that is not grouped.
    title: Option<String>,
    /// The sheet its quantities are for, when the list is by sheet.
    sheet: Option<u64>,
    /// Indexes into the job's items.
    rows: Vec<usize>,
}

/// The takeoff list as it is to be shown: what passes the filter, under its headings.
fn sections(app: &App, totals: &Totals) -> Vec<Section> {
    let view = &app.list;
    let needle = view.filter.trim().to_lowercase();
    let shown: Vec<usize> = (0..app.job.items.len())
        .filter(|i| {
            let item = &app.job.items[*i];
            (needle.is_empty()
                || item.name.to_lowercase().contains(&needle)
                || item.group.to_lowercase().contains(&needle))
                && view.kind.is_none_or(|k| item.what() == k)
                && (!view.on_sheet || app.current.is_some_and(|s| totals.on_sheet(item.id, s)))
        })
        .collect();
    let section = |title: &str, rows: Vec<usize>| Section {
        title: Some(title.to_string()),
        sheet: None,
        rows,
    };
    let mut out = match view.group_by {
        crate::GroupBy::Nothing => vec![Section {
            title: None,
            sheet: None,
            rows: shown,
        }],
        crate::GroupBy::Group => {
            let of = |i: &usize| app.job.items[*i].group.trim();
            let mut out: Vec<Section> = app
                .job
                .group_names()
                .iter()
                .map(|g| section(g, shown.iter().copied().filter(|i| of(i) == g).collect()))
                .collect();
            out.push(section(
                "No group",
                shown.iter().copied().filter(|i| of(i).is_empty()).collect(),
            ));
            out
        }
        crate::GroupBy::Kind => [
            (Kind::Count, "Counts"),
            (Kind::Length, "Lengths"),
            (Kind::Area, "Areas"),
            (Kind::Volume, "Volumes"),
        ]
        .into_iter()
        .map(|(kind, title)| {
            let of_kind = |i: &usize| app.job.items[*i].what() == kind;
            section(title, shown.iter().copied().filter(of_kind).collect())
        })
        .collect(),
        crate::GroupBy::Sheet => {
            let mut out: Vec<Section> = app
                .job
                .sheets
                .iter()
                .map(|s| Section {
                    title: Some(s.name.clone()),
                    sheet: Some(s.id),
                    rows: shown
                        .iter()
                        .copied()
                        .filter(|i| totals.on_sheet(app.job.items[*i].id, s.id))
                        .collect(),
                })
                .collect();
            let nowhere = |i: &usize| {
                let id = app.job.items[*i].id;
                !app.job.sheets.iter().any(|s| totals.on_sheet(id, s.id))
            };
            out.push(section(
                "Not on any sheet",
                shown.iter().copied().filter(nowhere).collect(),
            ));
            out
        }
    };
    // A heading with nothing under it says nothing.
    if view.group_by != crate::GroupBy::Nothing {
        out.retain(|s| !s.rows.is_empty());
    }
    out
}

/// One item's row in the takeoff list. `rename` is whether its name is typed here if it is
/// being renamed: an item listed under two sheets has one field, not two.
fn item_row(
    app: &mut App,
    ui: &mut egui::Ui,
    i: usize,
    total: String,
    groups: &[String],
    rename: bool,
    acts: &mut Vec<Act>,
) {
    let (id, name) = (app.job.items[i].id, app.job.items[i].name.clone());
    let touch = app.platform.touch;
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
        if rename
            && app
                .rename
                .as_ref()
                .is_some_and(|r| r.what == Named::Item(id))
        {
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
            if !touch {
                row.context_menu(|ui| item_menu(ui, id, groups, acts));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // No right button on a screen that is touched: the row's menu is a button.
            if touch {
                ui.menu_button("•••", |ui| item_menu(ui, id, groups, acts));
            }
            if app.counting(id) {
                ui.spinner();
            }
            ui.strong(total);
        });
    });
}

/// What can be done with an item in the takeoff list.
fn item_menu(ui: &mut egui::Ui, id: u64, groups: &[String], acts: &mut Vec<Act>) {
    if ui.action_button("Rename").clicked() {
        acts.push(Act::Rename(id));
    }
    ui.action_menu("Put in group", |ui| {
        for group in groups {
            if ui.button(group).clicked() {
                acts.push(Act::Group(id, group.clone()));
            }
        }
        if ui.action_button("No group").clicked() {
            acts.push(Act::Group(id, String::new()));
        }
        ui.label(
            RichText::new("For a new group, type its name under Group in the item's details.")
                .weak()
                .small(),
        );
    });
    if ui.action_button("Delete item").clicked() {
        acts.push(Act::Delete(id));
    }
}

/// The controls that say which items are listed and under what headings.
fn list_controls(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.list.filter)
                .hint_text("Filter by name or group")
                .desired_width(150.0),
        );
        ui.checkbox(&mut app.list.on_sheet, "On this sheet")
            .on_hover_text(
                "List only items with something counted or measured on the sheet on screen",
            );
    });
    ui.horizontal_wrapped(|ui| {
        let kinds = [
            (None, "All kinds"),
            (Some(Kind::Count), "Counts"),
            (Some(Kind::Length), "Lengths"),
            (Some(Kind::Area), "Areas"),
            (Some(Kind::Volume), "Volumes"),
        ];
        if app.platform.touch {
            // A button for each, not a list to open.
            for (kind, label) in kinds {
                let label = if kind.is_none() { "All" } else { label };
                ui.selectable_value(&mut app.list.kind, kind, label);
            }
            ui.end_row();
            ui.label("By");
            for by in crate::GroupBy::ALL {
                ui.selectable_value(&mut app.list.group_by, by, by.label());
            }
            if app.list.filtering() && ui.button("Clear").clicked() {
                app.list.filter.clear();
                app.list.kind = None;
                app.list.on_sheet = false;
            }
            return;
        }
        let chosen = kinds
            .iter()
            .find(|k| k.0 == app.list.kind)
            .map_or("All kinds", |k| k.1);
        egui::ComboBox::from_id_salt("list-kind")
            .width(84.0)
            .selected_text(chosen)
            .show_ui(ui, |ui| {
                for (kind, label) in kinds {
                    ui.selectable_value(&mut app.list.kind, kind, label);
                }
            })
            .response
            .on_hover_text("List only items of one kind");
        egui::ComboBox::from_id_salt("list-group")
            .width(96.0)
            .selected_text(app.list.group_by.label())
            .show_ui(ui, |ui| {
                for by in crate::GroupBy::ALL {
                    ui.selectable_value(&mut app.list.group_by, by, by.label());
                }
            })
            .response
            .on_hover_text("List the items under headings: the group each is in, its kind, or the sheets with what is on each");
        // Here rather than beside the filter, where it would not fit at the docked width.
        if app.list.filtering()
            && ui
                .action_button("Clear")
                .on_hover_text("List every item again")
                .clicked()
        {
            app.list.filter.clear();
            app.list.kind = None;
            app.list.on_sheet = false;
        }
    });
}

fn items_body(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.strong("Takeoff");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (label, hint) = if app.list.popped {
                ("Dock", "Put the list back at the side of the window")
            } else {
                (
                    "Pop out",
                    "Show the list in a window of its own, to put on another screen",
                )
            };
            if app.platform.popout && ui.action_small_button(label).on_hover_text(hint).clicked() {
                app.list.popped = !app.list.popped;
                app.view.fit();
            }
            if !app.job.items.is_empty() {
                let all_shown = app.job.items.iter().all(|i| !i.hidden);
                let label = if all_shown { "Hide all" } else { "Show all" };
                if ui
                    .action_small_button(label)
                    .on_hover_text(
                        "Show or hide every item on the sheets. Hidden items are still counted.",
                    )
                    .clicked()
                {
                    let ids: Vec<u64> = app.job.items.iter().map(|i| i.id).collect();
                    for id in ids {
                        app.set_hidden(id, all_shown);
                    }
                }
            }
        });
    });
    ui.separator();
    ui.horizontal(|ui| {
        let kinds = [
            (Kind::Count, "+ Count", "A new symbol to count"),
            (
                Kind::Length,
                "+ Length",
                "A new size or type of run to measure",
            ),
            (
                Kind::Area,
                "+ Area",
                "A new area to measure: a slab, a pad, a floor finish",
            ),
            (
                Kind::Volume,
                "+ Volume",
                "A new volume to measure: areas with a height or depth",
            ),
        ];
        for (kind, label, hint) in kinds {
            if ui.action_button(label).on_hover_text(hint).clicked() && app.may_switch() {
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
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!app.finding(), crate::theme::ActionButton::new("Find symbols…"))
            .on_hover_text("Look through every sheet for shapes that repeat, and choose which to add as counts")
            .clicked()
        {
            app.find_symbols();
        }
        if app.finding() {
            ui.spinner();
        }
        if ui
            .add_enabled(!app.tagging(), crate::theme::ActionButton::new("Find tags…"))
            .on_hover_text("Look through every sheet for tags written on it, such as LP-1 or EF-3, and choose which to count")
            .clicked()
        {
            app.find_tags();
        }
        if app.tagging() {
            ui.spinner();
        }
        if ui
            .action_button("Count text…")
            .on_hover_text("Count a tag written on the sheets, such as LP-1, on every sheet")
            .clicked()
        {
            // The dialog shows the status as what went wrong, so it starts clear.
            app.status.clear();
            app.dialog = Some(Dialog::Text {
                text: String::new(),
                whole_word: true,
            });
        }
    });
    if !app.job.items.is_empty() {
        ui.add_space(2.0);
        list_controls(app, ui);
    }
    ui.add_space(4.0);
    let totals = app.totals();
    let summary = totals.summary.clone();
    let unit = app.job.unit;
    let groups = app.job.group_names();
    let listed = sections(app, &totals);
    let mut acts: Vec<Act> = Vec::new();
    let selected = app
        .active
        .and_then(|id| app.job.items.iter().position(|i| i.id == id));
    // With an item selected the list takes at most a little under half the height, so its
    // details below are on screen however long the list is.
    let mut list = egui::ScrollArea::vertical()
        .id_salt("takeoff-rows")
        .auto_shrink([false, true]);
    if selected.is_some() {
        list = list.max_height(ui.available_height() * 0.45);
    }
    list.show(ui, |ui| {
        // An item being renamed has its field in the first row it is listed in.
        let mut renaming = true;
        let mut rows = |app: &mut App, ui: &mut egui::Ui, section: &Section, acts: &mut Vec<Act>| {
            for i in &section.rows {
                let (id, kind) = (app.job.items[*i].id, app.job.items[*i].what());
                let total = quantity_text(&totals, unit, id, kind, section.sheet);
                let being_renamed = app.rename.as_ref().is_some_and(|r| r.what == Named::Item(id));
                item_row(app, ui, *i, total, &groups, renaming || !being_renamed, acts);
                if being_renamed {
                    renaming = false;
                }
            }
        };
        for section in &listed {
            let Some(title) = &section.title else {
                rows(app, ui, section, &mut acts);
                continue;
            };
            // What the heading adds up: symbols counted, when everything under it is a count.
            let counts = section
                .rows
                .iter()
                .all(|i| app.job.items[*i].what() == Kind::Count);
            let each: usize = section
                .rows
                .iter()
                .map(|i| {
                    let id = app.job.items[*i].id;
                    match section.sheet {
                        Some(sheet) => totals.count(id, sheet).map_or(0, |r| r.total),
                        None => totals.count_total(id),
                    }
                })
                .sum();
            let state = ui.make_persistent_id(("takeoff-section", app.list.group_by.label(), title));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state, true)
                .show_header(ui, |ui| {
                    // By sheet an item is under several headings: hiding it under one would
                    // hide it under all of them, so the tick box is left off there.
                    if section.sheet.is_none() && app.list.group_by != crate::GroupBy::Sheet {
                        let mut shown = section.rows.iter().all(|i| !app.job.items[*i].hidden);
                        if ui
                            .checkbox(&mut shown, "")
                            .on_hover_text("Show or hide everything under this heading on the sheets")
                            .changed()
                        {
                            for i in &section.rows {
                                let id = app.job.items[*i].id;
                                app.set_hidden(id, !shown);
                            }
                        }
                    }
                    ui.strong(title);
                    ui.label(RichText::new(format!("{}", section.rows.len())).weak());
                    if counts {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{each} ea")).weak());
                        });
                    }
                })
                .body_unindented(|ui| rows(app, ui, section, &mut acts));
        }
        if app.job.items.is_empty() {
            ui.label(RichText::new("Nothing yet. Add a count or a length, or choose a tool and click on the sheet.").weak());
        } else if listed.iter().all(|s| s.rows.is_empty()) {
            ui.label(RichText::new("No item matches the filter.").weak());
        } else if app.list.filtering() {
            let shown: std::collections::HashSet<usize> =
                listed.iter().flat_map(|s| s.rows.iter().copied()).collect();
            ui.label(
                RichText::new(format!("{} of {} items listed", shown.len(), app.job.items.len()))
                    .weak()
                    .small(),
            );
        }
    });
    if let Some(index) = selected {
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .id_salt("takeoff-details")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.separator();
                details(app, ui, index, &summary, &mut acts);
            });
    }
    // Count items whose settings were changed are counted again once the mouse is let go
    // and typing has stopped.
    let settled = !ui.input(|i| i.pointer.any_down()) && !ui.ctx().egui_wants_keyboard_input();
    if settled && !app.stale.is_empty() {
        let stale: Vec<u64> = app.stale.drain().collect();
        for id in stale {
            if app.job.item(id).is_some() {
                app.start_count(id);
            }
        }
    }
    for act in acts {
        match act {
            Act::Activate(id) => app.activate(id),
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
            Act::Group(id, group) => {
                app.edit(|job| job.set_item_group(id, &group));
            }
            Act::RemoveRun(item, run) => {
                app.selected = Some((item, run));
                app.delete_selected();
            }
        }
    }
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
    let mut group = app.job.items[index].group.clone();
    let mut code = app.job.items[index].code.clone();
    // One grid, so the three fields start at the same place.
    egui::Grid::new("item-fields")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label("Name");
            if ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(150.0))
                .changed()
            {
                app.job.items[index].name = name.clone();
                app.dirty = true;
            }
            ui.end_row();
            ui.label("Group");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut group)
                            .hint_text("none")
                            .desired_width(150.0),
                    )
                    .on_hover_text("A heading to list this item under, such as Lighting or Fire alarm. Choose By group above the list to see the items under their groups.")
                    .changed()
                {
                    app.job.items[index].group = group.clone();
                    app.dirty = true;
                }
                let known = app.job.group_names();
                if !known.is_empty() {
                    ui.action_menu("Choose", |ui| {
                        for name in known {
                            if ui.button(&name).clicked() {
                                acts.push(Act::Group(id, name));
                            }
                        }
                        if ui.action_button("No group").clicked() {
                            acts.push(Act::Group(id, String::new()));
                        }
                    });
                }
            });
            ui.end_row();
            ui.label("Code");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut code)
                        .hint_text("none")
                        .desired_width(150.0),
                )
                .on_hover_text("This item's code in your estimating program's database (its part or item number). It is written in the Part column of the Accubid export, so each row can be matched to a database item.")
                .changed()
            {
                app.job.items[index].code = code.clone();
                app.dirty = true;
            }
            ui.end_row();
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
    let outside: usize = summary
        .counts
        .iter()
        .filter(|r| r.item == id)
        .map(|r| r.outside)
        .sum();
    let count_items: Vec<(u64, String)> = app
        .job
        .items
        .iter()
        .filter(|i| i.is_count())
        .map(|i| (i.id, i.name.clone()))
        .collect();
    if let takeoff::job::ItemKind::Count(c) = &mut app.job.items[index].kind {
        if let Some(q) = &mut c.text {
            ui.label(
                RichText::new(format!(
                    "Counts the text \"{}\" written on the sheets",
                    q.text
                ))
                .weak(),
            );
            changed |= ui
                .checkbox(&mut q.whole_word, "Whole tags only")
                .on_hover_text("Don't count it inside a longer word or number")
                .changed();
            if ui
                .action_button("Count again")
                .on_hover_text("Search every sheet again. Your added and removed marks are kept.")
                .clicked()
            {
                acts.push(Act::Recount(id));
            }
        } else {
            match &mut c.symbol {
                Some(s) => {
                    ui.label(
                        RichText::new(format!("Symbol picked on {}", sheet_name(s.sheet))).weak(),
                    );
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
                    ui.horizontal(|ui| {
                        let mut bare = s.max_clutter.is_some();
                        if ui
                            .checkbox(&mut bare, "Skip copies with more drawn inside")
                            .on_hover_text("Leaves out a busier symbol that contains this one: a plain receptacle is then not also counted where a GFCI one is drawn. A line running through the symbol counts as extra too, so raise the allowance if plain copies go missing.")
                            .changed()
                        {
                            s.max_clutter = bare.then_some(0.25);
                            changed = true;
                        }
                        if let Some(limit) = &mut s.max_clutter {
                            let mut percent = *limit * 100.0;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut percent)
                                        .range(0.0..=300.0)
                                        .speed(0.5)
                                        .suffix(" % allowed"),
                                )
                                .changed()
                            {
                                *limit = percent / 100.0;
                                changed = true;
                            }
                        }
                    });
                    if ui
                        .action_button("Count again")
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
        }
        if outside > 0 {
            ui.label(
                RichText::new(format!(
                    "{} {} not counted because of the sheets' count regions.",
                    crate::count(outside, "found symbol"),
                    if outside == 1 { "is" } else { "are" }
                ))
                .small()
                .color(Color32::from_rgb(200, 120, 0)),
            );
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
        ui.add_space(6.0);
        ui.label(RichText::new("To order").small().strong());
        if let takeoff::job::ItemKind::Length(l) = &mut app.job.items[index].kind {
            ui.horizontal(|ui| {
                ui.label("Multiply by");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut l.multiplier)
                            .range(1.0..=500.0)
                            .speed(0.05),
                    )
                    .on_hover_text(
                        "How many times the run is pulled: 3 for three conductors in the conduit",
                    )
                    .changed();
                ui.label("Waste");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut l.waste)
                            .range(0.0..=100.0)
                            .speed(0.2)
                            .suffix(" %"),
                    )
                    .on_hover_text("Extra for cuts and scrap, added last")
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label("Drop / riser");
                let mut text = l.drop.as_ref().map_or(String::new(), |d| d.text.clone());
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("8ft")
                        .desired_width(60.0),
                );
                if field
                    .on_hover_text("Length that is not on the plan: down to a box, up to a tray. Added for each run and each counted symbol as set here.")
                    .changed()
                {
                    // Kept as typed; it adds nothing until it reads as a length.
                    l.drop = (!text.trim().is_empty()).then(|| takeoff::job::Depth {
                        meters: takeoff::scale::parse_length(&text, unit)
                            .map_or(0.0, |(m, _)| m),
                        text: text.clone(),
                    });
                    changed = true;
                }
                ui.label("×");
                changed |= ui
                    .add(egui::DragValue::new(&mut l.drops_per_run).range(0..=20))
                    .on_hover_text("Drops for each run: 2 is one at each end")
                    .changed();
                ui.label("per run");
            });
            ui.horizontal(|ui| {
                ui.label("and one per");
                let name = l
                    .drop_for
                    .and_then(|d| count_items.iter().find(|c| c.0 == d))
                    .map_or("nothing", |c| c.1.as_str());
                egui::ComboBox::from_id_salt("drop-for")
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut l.drop_for, None, "nothing")
                            .changed();
                        for (item, name) in &count_items {
                            changed |= ui
                                .selectable_value(&mut l.drop_for, Some(*item), name)
                                .changed();
                        }
                    })
                    .response
                    .on_hover_text("A count whose every counted symbol adds one more drop");
            });
            if l.drop.as_ref().is_some_and(|d| d.meters <= 0.0) {
                ui.label(
                    RichText::new("Can't read that drop as a length; try 8ft, 30in or 2.5m.")
                        .small()
                        .color(Color32::from_rgb(200, 120, 0)),
                );
            }
            if l.has_extras() {
                ui.horizontal(|ui| {
                    ui.label("Length to order");
                    ui.strong(fmt_length(summary.order_total(id), unit));
                });
            }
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
        if !volume {
            ui.horizontal(|ui| {
                ui.label("Perimeter");
                ui.strong(fmt_length(summary.perimeter_total(id), unit))
                    .on_hover_text("The length of the areas' outlines, without their cut-outs");
            });
        }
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
        // What a count item looks for changed: its count is out of date until it is counted
        // again, which happens by itself when the change is finished.
        if app.job.items[index].is_count() {
            app.stale.insert(id);
        }
    }
    let kind = app.job.items[index].what();
    let zones: Vec<&takeoff::job::ZoneRow> =
        summary.zones.iter().filter(|z| z.item == id).collect();
    if !zones.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("By zone").small().strong());
        egui::Grid::new("zone-rows")
            .striped(true)
            .num_columns(2)
            .show(ui, |ui| {
                for z in zones {
                    ui.label(if z.zone.is_empty() {
                        "(no zone)"
                    } else {
                        &z.zone
                    });
                    let mut text = match kind {
                        Kind::Count => format!("{:.0} ea", z.quantity),
                        Kind::Length => fmt_length(z.quantity, unit),
                        Kind::Area => fmt_quantity(z.quantity, unit, false),
                        Kind::Volume => fmt_quantity(z.quantity, unit, true),
                    };
                    if z.unscaled > 0 {
                        text.push_str(" +?");
                    }
                    ui.strong(text);
                    ui.end_row();
                }
            });
    }
    // Set apart from the item's data.
    ui.add_space(12.0);
    ui.separator();
    if ui.action_button("Delete item").clicked() {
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
                    .action_small_button("×")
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

/// What went wrong with what was typed in a dialog, under the field it is about, in a colour
/// that is seen.
fn dialog_message(app: &App, ui: &mut egui::Ui) {
    if !app.status.is_empty() {
        ui.label(RichText::new(&app.status).color(Color32::from_rgb(200, 120, 0)));
    }
}

/// Where the title of the dialog on screen is kept, to tell its first frame.
fn dialog_shown() -> egui::Id {
    egui::Id::new("dialog shown")
}

/// Whether this is the first frame the dialog is shown on. Its text field takes the keyboard
/// then, and only then, so that Tab can move on from it.
fn first_frame(ctx: &egui::Context, title: &'static str) -> bool {
    ctx.data_mut(|d| {
        let first = d.get_temp::<&'static str>(dialog_shown()) != Some(title);
        d.insert_temp(dialog_shown(), title);
        first
    })
}

/// Whether Enter answers a dialog with this one text field. Not when the keyboard is on a
/// button, a tick box or a number being dragged: Enter there means that control. A single-line
/// field lets go of the keyboard on the frame Enter is pressed in it, so that counts too.
fn entered(ctx: &egui::Context, enter: bool, field: &egui::Response) -> bool {
    let focus = ctx.memory(|m| m.focused());
    enter && (field.lost_focus() || focus.is_none() || focus == Some(field.id))
}

pub fn dialogs(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let Some(mut dialog) = app.dialog.take() else {
        ctx.data_mut(|d| d.remove::<&'static str>(dialog_shown()));
        return;
    };
    // Enter answers the dialog when the keyboard is on its text field or on nothing (the canvas
    // and the shortcuts leave keys alone while a dialog is open): see [`entered`].
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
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
                    let entered = entered(&ctx, enter, &field);
                    dialog_message(app, ui);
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
                        if ui.action_button("Set scale").clicked() || entered {
                            if app.apply_calibration(*a, *b, text, *scope) {
                                keep = false;
                            } else if entered {
                                // Typed wrong: the keyboard goes back to the field to fix it.
                                field.request_focus();
                            }
                        }
                        if ui.action_button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            app.calibrate.clear();
                            keep = false;
                        }
                    });
                });
        }
        Dialog::Found { list, left_out } => {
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
                    if !left_out.is_empty() {
                        let (was, them) = if left_out.len() == 1 {
                            ("was", "it")
                        } else {
                            ("were", "them")
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} {was} too large to search together with the rest: symbols you add are still counted on {them}.",
                                crate::count(left_out.len(), "sheet"),
                            ))
                            .small(),
                        );
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("found").striped(true).num_columns(3).show(ui, |ui| {
                            // What each is added with depends on which bigger symbols
                            // are added too.
                            let wanted: std::collections::HashSet<usize> =
                                list.iter().filter(|f| f.add).map(|f| f.id).collect();
                            for f in list.iter_mut() {
                                ui.checkbox(&mut f.add, "");
                                preview(ui, &f.template);
                                ui.vertical(|ui| {
                                    ui.strong(format!("{} found", f.count_given(&wanted)));
                                    ui.label(
                                        RichText::new(format!(
                                            "on {}, {:.2} x {:.2} in on the sheet",
                                            crate::count(f.sheets(), "sheet"),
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
                            .add_enabled(ticked > 0, crate::theme::ActionButton::new(format!("Add {ticked} as counts")))
                            .clicked()
                        {
                            add = true;
                        }
                        if ui.action_button("Tick all").clicked() {
                            list.iter_mut().for_each(|f| f.add = true);
                        }
                        if ui.action_button("Untick all").clicked() {
                            list.iter_mut().for_each(|f| f.add = false);
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
            if add {
                let left_out = std::mem::take(left_out);
                app.add_found(std::mem::take(list), &left_out);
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
                    if first_frame(&ctx, "Height or depth") {
                        field.request_focus();
                    }
                    let entered = entered(&ctx, enter, &field);
                    dialog_message(app, ui);
                    ui.label(
                        RichText::new(format!("A bare number is in {}.", app.job.unit.name()))
                            .small()
                            .weak(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.action_button("Add volume").clicked() || entered {
                            if app.add_shape(outline.clone(), Some(text)) {
                                keep = false;
                            } else if entered {
                                // Typed wrong: the keyboard goes back to the field to fix it.
                                field.request_focus();
                            }
                        }
                        if ui.action_button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
        }
        Dialog::Zone { target, text } => {
            let names = app.job.zone_names();
            egui::Window::new("Zone")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label(match target {
                        ZoneTarget::Sheet(_) => "Zone for everything on this sheet:",
                        ZoneTarget::Rect(_) => "Zone for what is inside the box:",
                    });
                    let field = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("Level 2, Plant room, Phase 1")
                            .desired_width(200.0),
                    );
                    if first_frame(&ctx, "Zone") {
                        field.request_focus();
                    }
                    let entered = entered(&ctx, enter, &field);
                    dialog_message(app, ui);
                    if !names.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for name in &names {
                                if ui.small_button(name).clicked() {
                                    *text = name.clone();
                                }
                            }
                        });
                    }
                    if matches!(target, ZoneTarget::Sheet(_)) {
                        ui.label(RichText::new("Leave it empty for no zone.").small().weak());
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.action_button("Set zone").clicked() || entered {
                            if app.set_zone(*target, text) {
                                keep = false;
                            } else if entered {
                                // Typed wrong: the keyboard goes back to the field to fix it.
                                field.request_focus();
                            }
                        }
                        if ui.action_button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
        }
        Dialog::Revise {
            sheet,
            file,
            pages,
            page,
            all,
        } => {
            let name = |p: &std::path::Path| {
                p.file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned())
            };
            let old = app
                .job
                .sheet(*sheet)
                .map(|s| (s.name.clone(), name(&s.file)));
            let (sheet_name, old_file) = old.unwrap_or_default();
            egui::Window::new("Replace with revision")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label(format!("{sheet_name} will show {}.", name(file)));
                    ui.label(
                        RichText::new("Everything taken off the sheet stays where it is. Symbols are counted again on the new drawing, and what changed is highlighted so you can check it.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    ui.add_enabled_ui(!*all, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Page of the revised PDF");
                            ui.add(egui::DragValue::new(page).range(1..=*pages));
                            ui.label(format!("of {pages}"));
                        });
                    });
                    ui.checkbox(
                        all,
                        format!("Do the same for every sheet from {old_file}, page for page"),
                    );
                    dialog_message(app, ui);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        // No field here: Enter on the page number or the tick box is theirs.
                        let entered = enter && ctx.memory(|m| m.focused()).is_none();
                        if (ui.action_button("Replace").clicked() || entered)
                            && app.revise(*sheet, file, page.saturating_sub(1), *all)
                        {
                            keep = false;
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
        }
        Dialog::Text { text, whole_word } => {
            egui::Window::new("Count text")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("Text to count on every sheet:");
                    let field = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("LP-1")
                            .desired_width(200.0),
                    );
                    if first_frame(&ctx, "Count text") {
                        field.request_focus();
                    }
                    let entered = entered(&ctx, enter, &field);
                    dialog_message(app, ui);
                    ui.checkbox(whole_word, "Whole tags only")
                        .on_hover_text("Don't count it inside a longer word or number: 52 is not counted in 152");
                    ui.label(
                        RichText::new("Finds text the PDF holds as text. Lettering drawn as lines can't be found this way. For a tag written on two lines, type both with a slash between: P1 / 4 counts P1 with 4 written under it.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.action_button("Count").clicked() || entered {
                            if app.count_text(text, *whole_word) {
                                keep = false;
                            } else if entered {
                                // Typed wrong: the keyboard goes back to the field to fix it.
                                field.request_focus();
                            }
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
        }
        Dialog::Tags { list } => {
            let mut add = false;
            egui::Window::new("Tags on the sheets")
                .collapsible(false)
                .resizable(false)
                .default_width(380.0)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label("These read as tags. Tick the ones to count on every sheet.");
                    ui.label(
                        RichText::new("Capitals with a number, written on their own. Ratings such as 120V are left out, and so are tags without a number (GFI, WP): count those with Count text. Lettering drawn as lines can't be found. A tag with a second line written under it is listed again with that line, unticked: P1 / 4 is P1 with 4 under it.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("tags").striped(true).num_columns(3).show(ui, |ui| {
                            for t in list.iter_mut() {
                                ui.checkbox(&mut t.add, RichText::new(&t.text).strong());
                                ui.label(format!("{} found", t.count));
                                ui.label(
                                    RichText::new(format!("on {}", crate::count(t.sheets, "sheet")))
                                        .small()
                                        .weak(),
                                );
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ticked = list.iter().filter(|t| t.add).count();
                        if ui
                            .add_enabled(ticked > 0, crate::theme::ActionButton::new(format!("Add {ticked} as counts")))
                            .clicked()
                        {
                            add = true;
                        }
                        if ui.action_button("Tick all").clicked() {
                            list.iter_mut().for_each(|t| t.add = true);
                        }
                        if ui.action_button("Untick all").clicked() {
                            list.iter_mut().for_each(|t| t.add = false);
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
            if add {
                app.add_tags(list);
                keep = false;
            }
        }
        Dialog::Names { list } => {
            let mut apply = false;
            egui::Window::new("Sheet names")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("These sheet numbers were read from the title blocks. Tick the ones to use.");
                    ui.label(
                        RichText::new("A guess from the lettering at the edge of each sheet: correct any that are wrong.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("names").striped(true).num_columns(3).show(ui, |ui| {
                            for n in list.iter_mut() {
                                ui.checkbox(&mut n.apply, "");
                                ui.label(&n.old);
                                ui.add(egui::TextEdit::singleline(&mut n.new).desired_width(120.0));
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ticked = list.iter().filter(|n| n.apply).count();
                        if ui
                            .add_enabled(ticked > 0, crate::theme::ActionButton::new(format!("Rename {ticked}")))
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
            if apply {
                app.apply_names(list);
                keep = false;
            }
        }
        Dialog::Overlaps { list } => {
            let mut apply = false;
            let mut show = None;
            // To one side, so the sheet and the boxes offered on it can be seen.
            egui::Window::new("Drawn on two sheets")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::RIGHT_TOP, [-12.0, 70.0])
                .default_width(460.0)
                .show(&ctx, |ui| {
                    ui.label("These parts of sheets are also drawn on an earlier sheet, going by the column lines they share.");
                    ui.label("Tick the ones to leave out of the count.");
                    ui.label(
                        RichText::new("Read from the grid bubbles: look at each one before using it. A box takes out found symbols and tags, not runs, areas or marks added by hand.")
                            .small()
                            .weak(),
                    );
                    ui.add_space(4.0);
                    let name = |id: u64| app.job.sheet(id).map_or(String::new(), |s| s.name.clone());
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("overlaps").striped(true).num_columns(4).show(ui, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                            for o in list.iter_mut() {
                                ui.checkbox(&mut o.apply, "");
                                ui.vertical(|ui| {
                                    ui.label(format!(
                                        "{}: grids {}",
                                        name(o.found.sheet),
                                        o.grids()
                                    ));
                                    let mut note = format!("also on {}", name(o.found.other));
                                    if o.found.overlap.whole {
                                        note += ": the same grid on both, perhaps another floor or trade";
                                    } else if (o.found.overlap.scale - 1.0).abs() > 0.03 {
                                        note += ", at another scale";
                                    }
                                    ui.label(RichText::new(note).small().weak());
                                });
                                let inside = app.job.counted_inside(o.found.sheet, o.found.rect);
                                ui.label(format!("{inside} counted"));
                                if ui
                                    .action_button("Show")
                                    .on_hover_text("Show this sheet, with the box drawn on it")
                                    .clicked()
                                {
                                    show = Some(o.found.sheet);
                                }
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ticked = list.iter().filter(|o| o.apply).count();
                        if ui
                            .add_enabled(ticked > 0, crate::theme::ActionButton::new(format!("Leave out {ticked}")))
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui.action_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
            if let Some(sheet) = show
                && app.current != Some(sheet)
            {
                app.show_sheet(sheet);
            }
            if apply {
                app.apply_overlaps(list);
                keep = false;
            }
        }
        Dialog::ConfirmOpen { path } => {
            let path = path.clone();
            egui::Window::new("Unsaved takeoff")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("This takeoff has changes that are not saved.");
                    ui.label(
                        RichText::new(format!("Opening {} replaces it.", path.display()))
                            .small()
                            .weak(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.action_button("Save, then open").clicked() {
                            keep = false;
                            files::save(app, Then::Open(path.clone()));
                        }
                        if ui.action_button("Open without saving").clicked() {
                            keep = false;
                            app.open_job(&path);
                        }
                        if ui.action_button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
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
                        if ui.action_button("Save").clicked() {
                            keep = false;
                            files::save(app, Then::Close);
                        }
                        if ui.action_button("Don't save").clicked() {
                            keep = false;
                            app.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.action_button("Cancel").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            keep = false;
                        }
                    });
                });
        }
    }
    if keep {
        app.dialog = Some(dialog);
    } else {
        ctx.data_mut(|d| d.remove::<&'static str>(dialog_shown()));
    }
}
