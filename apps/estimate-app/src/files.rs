//! Asking for a file: the system's dialogs on a desktop, and the app's own browser over its
//! one folder where there are none (a tablet).

use crate::theme::ActionUi;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, RichText};

use crate::App;

/// What follows a save that had to ask for a name first.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Nothing,
    /// Open this takeoff over the saved one.
    Open(PathBuf),
    /// Close the window.
    Close,
}

/// What a file is being asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    AddDrawings,
    OpenTakeoff,
    SaveTakeoff(Then),
    ExportCsv,
    ExportAccubid,
    /// A folder for the marked-up PDFs.
    ExportMarked,
    /// A revised drawing for this sheet.
    Revision(u64),
}

/// How the answer is given.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Existing files, any number of them.
    Many,
    /// One existing file.
    One,
    /// A file to write, named here.
    Write,
    /// A folder to write into, named here.
    Folder,
}

impl Ask {
    fn title(&self) -> &'static str {
        match self {
            Ask::AddDrawings => "Add drawings",
            Ask::OpenTakeoff => "Open takeoff",
            Ask::SaveTakeoff(_) => "Save takeoff",
            Ask::ExportCsv => "Export quantities",
            Ask::ExportAccubid => "Export for Accubid",
            Ask::ExportMarked => "Folder for the marked-up PDFs",
            Ask::Revision(_) => "Revised drawing",
        }
    }

    /// The kind of file, and its extension.
    fn filter(&self) -> (&'static str, &'static str) {
        match self {
            Ask::AddDrawings | Ask::Revision(_) | Ask::ExportMarked => ("PDF", "pdf"),
            Ask::OpenTakeoff | Ask::SaveTakeoff(_) => ("takeoff", "json"),
            Ask::ExportCsv | Ask::ExportAccubid => ("CSV", "csv"),
        }
    }

    /// The name offered for what is written.
    fn offered(&self) -> &'static str {
        match self {
            Ask::SaveTakeoff(_) => "takeoff.json",
            Ask::ExportCsv => "takeoff.csv",
            Ask::ExportAccubid => "takeoff-accubid.csv",
            Ask::ExportMarked => "marked",
            _ => "",
        }
    }

    fn kind(&self) -> Kind {
        match self {
            Ask::AddDrawings => Kind::Many,
            Ask::OpenTakeoff | Ask::Revision(_) => Kind::One,
            Ask::SaveTakeoff(_) | Ask::ExportCsv | Ask::ExportAccubid => Kind::Write,
            Ask::ExportMarked => Kind::Folder,
        }
    }
}

/// The app's own file browser, open on a question.
pub struct Browser {
    ask: Ask,
    /// The folder shown: the app's folder or one inside it.
    dir: PathBuf,
    /// The name typed, for what is written.
    name: String,
    /// The files ticked, where several can be chosen.
    ticked: BTreeSet<PathBuf>,
    problem: Option<String>,
    /// The file there already that was asked about: choosing it again writes over it.
    replacing: Option<PathBuf>,
}

/// Ask for a file. The answer is acted on at once from a system dialog, or when the app's
/// own browser is answered.
pub fn ask(app: &mut App, ask: Ask) {
    match app.platform.folder.clone() {
        Some(folder) => {
            if let Err(e) = std::fs::create_dir_all(&folder) {
                app.say(format!("Can't use {}: {e}", folder.display()));
                return;
            }
            // Start where the takeoff is, or beside its first drawing, when that is in the
            // folder.
            let drawing = app.job.sheets.first().map(|s| s.file.as_path());
            let dir = app
                .job_path
                .as_deref()
                .or(drawing)
                .and_then(Path::parent)
                .filter(|d| d.starts_with(&folder) && d.is_dir())
                .map_or(folder, Path::to_path_buf);
            let name = match (&ask, app.job_path.as_deref().and_then(Path::file_stem)) {
                // Its own name, to save it again; a name nothing has yet, for a new one.
                (Ask::SaveTakeoff(_), Some(_)) => {
                    app.job_path.as_deref().map_or_else(String::new, file_name)
                }
                (Ask::SaveTakeoff(_), None) => (1..)
                    .map(|n| match n {
                        1 => "takeoff.json".to_string(),
                        n => format!("takeoff {n}.json"),
                    })
                    .find(|name| !dir.join(name).exists())
                    .unwrap_or_default(),
                (_, None) => ask.offered().to_string(),
                (Ask::ExportCsv, Some(stem)) => format!("{}.csv", stem.to_string_lossy()),
                (Ask::ExportAccubid, Some(stem)) => {
                    format!("{}-accubid.csv", stem.to_string_lossy())
                }
                (Ask::ExportMarked, Some(stem)) => format!("{} marked", stem.to_string_lossy()),
                _ => String::new(),
            };
            app.browser = Some(Browser {
                ask,
                dir,
                name,
                ticked: BTreeSet::new(),
                problem: None,
                replacing: None,
            });
        }
        None => system(app, ask),
    }
}

/// Save the takeoff where it is, or ask where; then do what follows.
pub fn save(app: &mut App, then: Then) {
    match app.job_path.clone() {
        Some(path) => {
            if app.save_job(&path) {
                follow(app, then);
            }
        }
        None => ask(app, Ask::SaveTakeoff(then)),
    }
}

fn follow(app: &mut App, then: Then) {
    match then {
        Then::Nothing => {}
        Then::Open(path) => app.open_job(&path),
        Then::Close => {
            app.allow_close = true;
            if let Some(ctx) = &app.ctx {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// Act on the files chosen for a question.
fn answer(app: &mut App, ask: Ask, mut paths: Vec<PathBuf>) {
    let Some(first) = paths.first().cloned() else {
        return;
    };
    match ask {
        Ask::AddDrawings => {
            paths.sort();
            app.add_files(&paths);
        }
        Ask::OpenTakeoff => app.request_open(&first),
        Ask::SaveTakeoff(then) => {
            if app.save_job(&first) {
                follow(app, then);
            }
        }
        Ask::ExportCsv => app.export_csv(&first),
        Ask::ExportAccubid => app.export_accubid(&first),
        Ask::ExportMarked => app.export_marked(&first),
        Ask::Revision(sheet) => app.ask_revision(sheet, first),
    }
}

#[cfg(not(target_os = "ios"))]
fn system(app: &mut App, ask: Ask) {
    let (what, extension) = ask.filter();
    let dialog = rfd::FileDialog::new().set_title(ask.title());
    let paths = match ask.kind() {
        Kind::Many => dialog
            .add_filter(what, &[extension])
            .pick_files()
            .unwrap_or_default(),
        Kind::One => dialog
            .add_filter(what, &[extension])
            .pick_file()
            .into_iter()
            .collect(),
        Kind::Write => dialog
            .add_filter(what, &[extension])
            .set_file_name(ask.offered())
            .save_file()
            .into_iter()
            .collect(),
        Kind::Folder => dialog.pick_folder().into_iter().collect(),
    };
    answer(app, ask, paths);
}

#[cfg(target_os = "ios")]
fn system(app: &mut App, _ask: Ask) {
    app.say("There is no folder to keep files in.");
}

/// A name typed for a file or folder, as it will be used: inside the folder shown, with the
/// extension it needs. `Err` says what is wrong with it.
fn named(dir: &Path, name: &str, extension: Option<&str>) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give it a name.".into());
    }
    if name.starts_with('.') || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0')) {
        return Err("A name can't start with a dot or have / \\ or : in it.".into());
    }
    let mut path = dir.join(name);
    if let Some(extension) = extension
        && !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        path = dir.join(format!("{name}.{extension}"));
    }
    Ok(path)
}

/// What is in a folder: the folders, then the files with the extension, each by name.
fn listing(dir: &Path, extension: &str) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let hidden = path
            .file_name()
            .is_none_or(|n| n.to_string_lossy().starts_with('.'));
        // A link could lead out of the app's folder.
        let link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
        if hidden || link {
            continue;
        }
        if path.is_dir() {
            folders.push(path);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        {
            files.push(path);
        }
    }
    let by_name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    folders.sort_by_key(by_name);
    files.sort_by_key(by_name);
    Ok((folders, files))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The app's own browser, when it is open.
pub fn browser(app: &mut App, ui: &mut egui::Ui) {
    let (Some(mut b), Some(root)) = (app.browser.take(), app.platform.folder.clone()) else {
        return;
    };
    let ctx = ui.ctx().clone();
    let kind = b.ask.kind();
    let (what, extension) = b.ask.filter();
    let mut chosen: Option<Vec<PathBuf>> = None;
    let mut keep = true;
    let screen = ctx.content_rect();
    egui::Window::new(b.ask.title())
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(&ctx, |ui| {
            ui.set_width((screen.width() - 80.0).clamp(280.0, 520.0));
            // Where this is: the folder's own name, and the way down into it.
            ui.horizontal_wrapped(|ui| {
                let inside = b.dir.strip_prefix(&root).unwrap_or(Path::new(""));
                // The app's folder goes by the app's name, as it does in the Files app.
                let mut to = None;
                if ui.link("StubUp").clicked() {
                    to = Some(root.clone());
                }
                let mut at = root.clone();
                for part in inside.components() {
                    at.push(part);
                    ui.weak("/");
                    if ui
                        .link(part.as_os_str().to_string_lossy().into_owned())
                        .clicked()
                    {
                        to = Some(at.clone());
                    }
                }
                if let Some(to) = to {
                    b.dir = to;
                    b.ticked.clear();
                }
            });
            ui.separator();
            let listed = listing(&b.dir, extension);
            let height = (screen.height() - 260.0).clamp(120.0, 420.0);
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| match &listed {
                    Err(e) => {
                        ui.colored_label(
                            Color32::from_rgb(200, 120, 0),
                            format!("Can't read it: {e}"),
                        );
                    }
                    Ok((folders, files)) => {
                        if folders.is_empty() && files.is_empty() {
                            ui.weak(match kind {
                                Kind::Many | Kind::One => format!(
                                    "No {what} files here. Put them in this folder (it is in \
                                     the Files app, under this app's name), then come back."
                                ),
                                Kind::Write | Kind::Folder => "Nothing here yet.".to_string(),
                            });
                        }
                        for folder in folders {
                            if ui
                                .selectable_label(false, format!("{}  ›", file_name(folder)))
                                .clicked()
                            {
                                b.dir = folder.clone();
                                b.ticked.clear();
                            }
                        }
                        for file in files {
                            let name = file_name(file);
                            match kind {
                                Kind::Many => {
                                    let mut on = b.ticked.contains(file);
                                    if ui.checkbox(&mut on, name).changed() {
                                        if on {
                                            b.ticked.insert(file.clone());
                                        } else {
                                            b.ticked.remove(file);
                                        }
                                    }
                                }
                                Kind::One => {
                                    if ui.selectable_label(false, name).clicked() {
                                        chosen = Some(vec![file.clone()]);
                                    }
                                }
                                // What is there already: a tap takes its name, to write
                                // over it.
                                Kind::Write => {
                                    if ui.selectable_label(b.name == name, &name).clicked() {
                                        b.name = name;
                                    }
                                }
                                Kind::Folder => {
                                    ui.weak(name);
                                }
                            }
                        }
                    }
                });
            ui.separator();
            if matches!(kind, Kind::Write | Kind::Folder) {
                ui.horizontal(|ui| {
                    ui.label(if kind == Kind::Folder {
                        "New folder"
                    } else {
                        "Name"
                    });
                    ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(f32::INFINITY));
                });
            }
            if let Some(problem) = &b.problem {
                ui.colored_label(Color32::from_rgb(200, 120, 0), problem);
            }
            ui.horizontal(|ui| {
                match kind {
                    Kind::Many => {
                        let all = listed.as_ref().map_or(&[][..], |(_, files)| &files[..]);
                        let n = b.ticked.len();
                        let label = if n == 0 {
                            "Add".to_string()
                        } else {
                            format!("Add {n}")
                        };
                        if ui
                            .add_enabled(n > 0, crate::theme::ActionButton::new(label))
                            .clicked()
                        {
                            chosen = Some(b.ticked.iter().cloned().collect());
                        }
                        if ui
                            .add_enabled(
                                !all.is_empty(),
                                crate::theme::ActionButton::new("Tick all"),
                            )
                            .clicked()
                        {
                            b.ticked.extend(all.iter().cloned());
                        }
                    }
                    Kind::One => {}
                    Kind::Write => {
                        let target = named(&b.dir, &b.name, Some(extension));
                        let exists = target.as_ref().is_ok_and(|p| p.exists());
                        let own = matches!(b.ask, Ask::SaveTakeoff(_))
                            && target.as_ref().ok() == app.job_path.as_ref();
                        let label = if exists { "Replace" } else { "Save here" };
                        if ui.action_button(label).clicked() {
                            match target {
                                // What is there is written over on the second asking,
                                // unless it is the takeoff's own file being saved again.
                                Ok(path)
                                    if exists && !own && b.replacing.as_ref() != Some(&path) =>
                                {
                                    b.problem = Some(format!(
                                        "{} is there already. Choose Replace again to write \
                                         over it.",
                                        file_name(&path)
                                    ));
                                    b.replacing = Some(path);
                                }
                                Ok(path) => chosen = Some(vec![path]),
                                Err(e) => b.problem = Some(e),
                            }
                        }
                    }
                    Kind::Folder => {
                        if ui.action_button("Export here").clicked() {
                            match named(&b.dir, &b.name, None) {
                                Ok(path) if path.is_file() => {
                                    b.problem = Some("There is a file of that name.".into());
                                }
                                // The marked-up PDFs go by the drawings' names: not in
                                // among something else.
                                Ok(path)
                                    if std::fs::read_dir(&path)
                                        .is_ok_and(|mut d| d.next().is_some()) =>
                                {
                                    b.problem = Some(
                                        "That folder has things in it. Give a new name.".into(),
                                    );
                                }
                                Ok(path) => match std::fs::create_dir_all(&path) {
                                    Ok(()) => chosen = Some(vec![path]),
                                    Err(e) => b.problem = Some(format!("Can't make it: {e}")),
                                },
                                Err(e) => b.problem = Some(e),
                            }
                        }
                    }
                }
                if ui.action_button("Cancel").clicked() {
                    keep = false;
                }
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!("Showing {what} files and folders."))
                    .small()
                    .weak(),
            );
        });
    match chosen {
        Some(paths) => answer(app, b.ask, paths),
        None if keep => app.browser = Some(b),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_names_stay_in_the_folder() {
        let dir = Path::new("/files");
        assert_eq!(
            named(dir, " job ", Some("json")).unwrap(),
            dir.join("job.json")
        );
        assert_eq!(
            named(dir, "job.JSON", Some("json")).unwrap(),
            dir.join("job.JSON")
        );
        assert_eq!(
            named(dir, "v1.2", Some("csv")).unwrap(),
            dir.join("v1.2.csv")
        );
        assert_eq!(named(dir, "marked", None).unwrap(), dir.join("marked"));
        for bad in ["", "  ", "../up", "a/b", "a\\b", ".hidden", "c:x"] {
            assert!(named(dir, bad, Some("json")).is_err(), "{bad}");
        }
    }
}
