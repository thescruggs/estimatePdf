//! Asking for a file: the system's dialogs on a desktop; where there are none (a tablet), the
//! system's own picker for what comes from elsewhere and its sheet for what is handed on,
//! and the app's own browser over its one folder for the takeoffs kept there.

use crate::theme::ActionUi;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, RichText};

use crate::{App, Platform, fresh_name};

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

    /// The kind of file, and the extensions it goes by.
    fn filter(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Ask::AddDrawings | Ask::Revision(_) | Ask::ExportMarked => ("PDF", &["pdf"]),
            Ask::OpenTakeoff | Ask::SaveTakeoff(_) => {
                ("takeoff", &[crate::TAKEOFF_EXTENSION, "json"])
            }
            Ask::ExportCsv | Ask::ExportAccubid => ("CSV", &["csv"]),
        }
    }

    /// The extension of what is written.
    fn written(&self, platform: &Platform) -> &'static str {
        match self {
            Ask::OpenTakeoff | Ask::SaveTakeoff(_) => platform.takeoff_extension(),
            other => other.filter().1[0],
        }
    }

    /// The name offered for what is written.
    fn offered(&self, platform: &Platform) -> String {
        match self {
            Ask::SaveTakeoff(_) => format!("takeoff.{}", platform.takeoff_extension()),
            Ask::ExportCsv => "takeoff.csv".to_string(),
            Ask::ExportAccubid => "takeoff-accubid.csv".to_string(),
            Ask::ExportMarked => "marked".to_string(),
            _ => String::new(),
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

/// What the system's picker is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// PDFs, any number of them.
    Drawings,
    /// One PDF.
    Drawing,
    /// One takeoff.
    Takeoff,
}

/// Something the system has to tell the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The answer to the last [`System::pick`]: copies of the files chosen, which are the
    /// app's to move; none when it was called off.
    Picked(Vec<PathBuf>),
    /// Files another app sent to be opened: copies, the app's to move.
    Opened(Vec<PathBuf>),
    /// The pencil was tapped twice on its side.
    PencilTap,
    /// The pencil was squeezed: where it was held over the window, in points, if the system
    /// could tell.
    PencilSqueeze(Option<[f32; 2]>),
}

/// What the system itself offers for files where the dialogs library does not reach (an
/// iPad): its picker, which shows every place files are kept (iCloud Drive, other apps'
/// folders), and its sheet for handing files to other apps.
pub trait System {
    /// Ask for files with the system's picker. The answer comes from `events`.
    fn pick(&self, what: Pick);
    /// Offer files to other apps (saving to a folder, mail, AirDrop). `from` is the place
    /// on the screen that was pressed to ask for it.
    fn share(&self, files: &[PathBuf], from: egui::Rect);
    /// What has happened since this was last asked.
    fn events(&self) -> Vec<Event>;
    /// The app's folder in iCloud Drive, once the system has said where it is. `None` where
    /// there is none: not signed in, turned off for the app, or not set up for it.
    fn cloud(&self) -> Option<PathBuf> {
        None
    }
    /// Have what is in a folder of iCloud Drive, but not yet on this device, fetched.
    fn fetch(&self, _folder: &Path) {}
}

/// Keep the app's folder where the setting says: on the device, or in iCloud Drive once the
/// system has said where that is. Every frame: the system finds iCloud Drive in its own
/// time, and it can be turned off under the app.
fn place(app: &mut App) {
    let Some(system) = &app.system else {
        return;
    };
    let cloud = system.cloud();
    app.cloud_there = cloud.is_some();
    let Some(now) = app.platform.folder.clone() else {
        return;
    };
    // The folder the app started with is the one on the device.
    let home = app.home.get_or_insert_with(|| now.clone()).clone();
    let want = match (app.in_cloud, cloud) {
        (true, Some(cloud)) => cloud,
        _ => home,
    };
    if want != now {
        if app.in_cloud {
            system.fetch(&want);
        }
        app.platform.folder = Some(want);
        // It was open on the other folder.
        app.browser = None;
    }
}

/// Keep the app's files in iCloud Drive, or on the device. What is in the other place stays
/// there.
pub fn keep_in_cloud(app: &mut App, on: bool) {
    app.in_cloud = on;
    place(app);
}

/// Take in what the system has to tell: files chosen in its picker, files sent by another
/// app, the pencil tapped. Every frame.
pub fn events(app: &mut App) {
    place(app);
    let Some(system) = &app.system else {
        return;
    };
    for event in system.events() {
        match event {
            Event::Picked(paths) => {
                let Some(ask) = app.picking.take() else {
                    continue;
                };
                let paths = bring_in(app, paths);
                if !paths.is_empty() {
                    answer(app, ask, paths);
                }
            }
            Event::Opened(paths) => {
                let paths = bring_in(app, paths);
                app.take_in(paths);
            }
            Event::PencilTap => app.pencil_tapped(),
            Event::PencilSqueeze(at) => app.pencil_squeezed(at.map(|[x, y]| egui::pos2(x, y))),
        }
    }
}

/// Move copies the system made into the app's folder, beside the takeoff: each under its
/// own name, or a name nothing has yet. A file that is there already, the same to the byte,
/// is used as it is.
fn bring_in(app: &mut App, copies: Vec<PathBuf>) -> Vec<PathBuf> {
    let Some(dir) = app.job_folder() else {
        return copies;
    };
    let mut brought = Vec::new();
    for copy in copies {
        // What is in the folder already stays where it is.
        if copy.parent() == Some(dir.as_path())
            || app
                .platform
                .folder
                .as_ref()
                .is_some_and(|f| copy.starts_with(f))
        {
            brought.push(copy);
            continue;
        }
        let Some(name) = copy.file_name() else {
            continue;
        };
        let mut to = dir.join(name);
        if to.exists() {
            if same_bytes(&copy, &to) {
                let _ = std::fs::remove_file(&copy);
                brought.push(to);
                continue;
            }
            let stem = copy
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            let extension = copy
                .extension()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            to = fresh_name(&dir, &stem, &extension);
        }
        // Across the edge of the app's folder a file can't always be renamed into place.
        let moved = std::fs::rename(&copy, &to).or_else(|_| {
            std::fs::copy(&copy, &to).map(|_| {
                let _ = std::fs::remove_file(&copy);
            })
        });
        match moved {
            Ok(()) => brought.push(to),
            Err(e) => app.say(format!("Couldn't bring in {}: {e}", file_name(&copy))),
        }
    }
    brought
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    size(a).is_some()
        && size(a) == size(b)
        && std::fs::read(a)
            .ok()
            .is_some_and(|x| std::fs::read(b).ok().as_ref() == Some(&x))
}

/// Write an export where nothing is kept and offer it to other apps with the system's
/// sheet: the quantities, the list for Accubid, or the marked-up drawings.
pub fn share(app: &mut App, what: &Ask) {
    if app.system.is_none() {
        return;
    }
    let out = std::env::temp_dir().join("StubUp share");
    let _ = std::fs::remove_dir_all(&out);
    if let Err(e) = std::fs::create_dir_all(&out) {
        app.say(format!("Couldn't write it: {e}"));
        return;
    }
    let stem = app
        .job_path
        .as_deref()
        .and_then(Path::file_stem)
        .map_or_else(
            || "takeoff".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
    let files = match what {
        Ask::ExportCsv => {
            let path = out.join(format!("{stem}.csv"));
            app.export_csv(&path);
            vec![path]
        }
        Ask::ExportAccubid => {
            let path = out.join(format!("{stem}-accubid.csv"));
            app.export_accubid(&path);
            vec![path]
        }
        Ask::ExportMarked => {
            app.export_marked(&out);
            listing(&out, &["pdf"])
                .map(|(_, files)| files)
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    let files: Vec<PathBuf> = files.into_iter().filter(|f| f.is_file()).collect();
    if files.is_empty() {
        return;
    }
    app.say(match files.len() {
        1 => format!("Choose where {} goes.", file_name(&files[0])),
        n => format!("Choose where the {n} marked-up PDFs go."),
    });
    if let Some(system) = &app.system {
        system.share(&files, app.share_from);
    }
}

/// Ask for a file. The answer is acted on at once from a system dialog, or when the system's
/// picker or the app's own browser is answered.
pub fn ask(app: &mut App, ask: Ask) {
    // What comes from elsewhere is chosen with the system's own picker, where it has one.
    let pick = match ask {
        Ask::AddDrawings => Some(Pick::Drawings),
        Ask::Revision(_) => Some(Pick::Drawing),
        _ => None,
    };
    if let (Some(system), Some(pick)) = (&app.system, pick) {
        system.pick(pick);
        app.picking = Some(ask);
        return;
    }
    match app.platform.folder.clone() {
        Some(folder) => {
            if let Err(e) = std::fs::create_dir_all(&folder) {
                app.say(format!("Can't use {}: {e}", folder.display()));
                return;
            }
            // Start where the takeoff is, or beside its first drawing, when that is in the
            // folder.
            let dir = app.job_folder().unwrap_or(folder);
            if app.in_cloud
                && let Some(system) = &app.system
            {
                system.fetch(&dir);
            }
            let extension = ask.written(&app.platform);
            let name = match (&ask, app.job_path.as_deref().and_then(Path::file_stem)) {
                // Its own name, to save it again; a name nothing has yet, for a new one.
                (Ask::SaveTakeoff(_), Some(_)) => {
                    app.job_path.as_deref().map_or_else(String::new, file_name)
                }
                (Ask::SaveTakeoff(_), None) => (1..)
                    .map(|n| match n {
                        1 => format!("takeoff.{extension}"),
                        n => format!("takeoff {n}.{extension}"),
                    })
                    .find(|name| !dir.join(name).exists())
                    .unwrap_or_default(),
                (_, None) => ask.offered(&app.platform),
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
pub(crate) fn answer(app: &mut App, ask: Ask, mut paths: Vec<PathBuf>) {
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
    let (what, extensions) = ask.filter();
    let dialog = rfd::FileDialog::new().set_title(ask.title());
    let paths = match ask.kind() {
        Kind::Many => dialog
            .add_filter(what, extensions)
            .pick_files()
            .unwrap_or_default(),
        Kind::One => dialog
            .add_filter(what, extensions)
            .pick_file()
            .into_iter()
            .collect(),
        Kind::Write => dialog
            .add_filter(what, &[ask.written(&app.platform)])
            .set_file_name(ask.offered(&app.platform))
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

/// A name typed for a file or folder, as it will be used: inside the folder shown, with an
/// extension it may have (the first, if it has none of them). `Err` says what is wrong with
/// it.
fn named(dir: &Path, name: &str, extensions: &[&str]) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give it a name.".into());
    }
    if name.starts_with('.') || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0')) {
        return Err("A name can't start with a dot or have / \\ or : in it.".into());
    }
    let mut path = dir.join(name);
    if let Some(first) = extensions.first()
        && !path
            .extension()
            .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
    {
        path = dir.join(format!("{name}.{first}"));
    }
    Ok(path)
}

/// What is in a folder: the folders, then the files with one of the extensions, each by name.
fn listing(dir: &Path, extensions: &[&str]) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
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
            .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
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
    let (what, extensions) = b.ask.filter();
    // What is written takes this platform's extension first.
    let written = b.ask.written(&app.platform);
    let mut accepted = vec![written];
    accepted.extend(extensions.iter().copied().filter(|x| *x != written));
    let touch = app.platform.touch;
    // What else the list of takeoffs offers, where there is no File menu to hold it.
    let mut also: Option<Ask> = None;
    let mut new_takeoff = false;
    let mut elsewhere = false;
    let mut moved = None;
    let mut chosen: Option<Vec<PathBuf>> = None;
    let mut keep = true;
    let screen = ctx.content_rect();
    let title = match b.ask {
        Ask::OpenTakeoff if touch => "Takeoffs",
        _ => b.ask.title(),
    };
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(&ctx, |ui| {
            ui.set_width((screen.width() - 80.0).clamp(280.0, 520.0));
            // The takeoffs on the device and those in iCloud Drive, where there are both.
            if touch && b.ask == Ask::OpenTakeoff && app.cloud_there {
                ui.horizontal(|ui| {
                    let mut cloud = app.in_cloud;
                    ui.selectable_value(&mut cloud, false, "On this device");
                    ui.selectable_value(&mut cloud, true, "iCloud Drive");
                    if cloud != app.in_cloud {
                        moved = Some(cloud);
                    }
                });
            }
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
            let listed = listing(&b.dir, extensions);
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
                                Kind::One if touch && b.ask == Ask::OpenTakeoff => {
                                    "No takeoffs here yet.".to_string()
                                }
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
                    Kind::One => {
                        if touch && b.ask == Ask::OpenTakeoff {
                            if ui
                                .button("New takeoff")
                                .on_hover_text("Put this takeoff away and start an empty one")
                                .clicked()
                            {
                                new_takeoff = true;
                            }
                            if ui
                                .add_enabled(
                                    !app.job.sheets.is_empty(),
                                    egui::Button::new("Save as…"),
                                )
                                .on_hover_text("Carry on in a copy of this takeoff under another name")
                                .clicked()
                            {
                                also = Some(Ask::SaveTakeoff(Then::Nothing));
                            }
                            if app.system.is_some()
                                && ui
                                    .button("From elsewhere…")
                                    .on_hover_text("Bring in a takeoff from iCloud Drive or another app's folder")
                                    .clicked()
                            {
                                elsewhere = true;
                            }
                        }
                    }
                    Kind::Write => {
                        let target = named(&b.dir, &b.name, &accepted);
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
                            match named(&b.dir, &b.name, &[]) {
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
                let close = if kind == Kind::One { "Close" } else { "Cancel" };
                if ui.action_button(close).clicked() {
                    keep = false;
                }
            });
            ui.add_space(2.0);
            let note = if touch && b.ask == Ask::OpenTakeoff {
                "A takeoff is saved by itself as you work.".to_string()
            } else {
                format!("Showing {what} files and folders.")
            };
            ui.label(RichText::new(note).small().weak());
        });
    if let Some(cloud) = moved {
        keep_in_cloud(app, cloud);
        ask(app, Ask::OpenTakeoff);
    } else if new_takeoff {
        app.new_job();
    } else if elsewhere {
        if let Some(system) = &app.system {
            system.pick(Pick::Takeoff);
            app.picking = Some(Ask::OpenTakeoff);
        }
    } else if let Some(next) = also {
        ask(app, next);
    } else {
        match chosen {
            Some(paths) => answer(app, b.ask, paths),
            None if keep => app.browser = Some(b),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_names_stay_in_the_folder() {
        let dir = Path::new("/files");
        assert_eq!(
            named(dir, " job ", &["json"]).unwrap(),
            dir.join("job.json")
        );
        assert_eq!(
            named(dir, "job.JSON", &["json"]).unwrap(),
            dir.join("job.JSON")
        );
        assert_eq!(named(dir, "v1.2", &["csv"]).unwrap(), dir.join("v1.2.csv"));
        assert_eq!(named(dir, "marked", &[]).unwrap(), dir.join("marked"));
        // A takeoff keeps either of the extensions it goes by, and is given the first.
        assert_eq!(
            named(dir, "job", &["stubup", "json"]).unwrap(),
            dir.join("job.stubup")
        );
        assert_eq!(
            named(dir, "job.json", &["stubup", "json"]).unwrap(),
            dir.join("job.json")
        );
        for bad in ["", "  ", "../up", "a/b", "a\\b", ".hidden", "c:x"] {
            assert!(named(dir, bad, &["json"]).is_err(), "{bad}");
        }
    }
}
