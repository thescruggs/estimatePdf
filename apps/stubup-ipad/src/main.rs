//! StubUp for iPad.
//!
//! The same takeoff window as the desktop app, set up as a tablet: files live in the app's own
//! folder (which the Files app shows) and are chosen in the app's own browser; things are
//! sized for fingers; an Apple Pencil draws while fingers move the sheet; and what needs
//! another program or window (Claude Code, the popped-out list) is left out.
//!
//! On a desktop this runs in a window the size of an iPad, to try the tablet behaviour with a
//! mouse: `stubup-ipad [--folder <dir>]`. The folder is `~/StubUp-iPad` unless given.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use estimate_app::{App, Platform};

/// Where the app's files are. On an iPad, the app's Documents folder: with file sharing on in
/// Info.plist it is what the Files app shows under "On My iPad ▸ StubUp".
fn folder() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    if cfg!(target_os = "ios") {
        return home.join("Documents");
    }
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--folder"
            && let Some(dir) = args.next()
        {
            return PathBuf::from(dir);
        }
    }
    home.join("StubUp-iPad")
}

fn main() -> eframe::Result {
    let folder = folder();
    // An 11-inch iPad on its side, in points.
    let viewport = egui::ViewportBuilder::default()
        .with_title("StubUp for iPad")
        .with_inner_size([1194.0, 834.0])
        .with_min_inner_size([744.0, 600.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "stubup-ipad",
        options,
        Box::new(move |cc| {
            let mut app = App::new();
            app.platform = Platform::tablet(folder);
            app.set_context(&cc.egui_ctx);
            app.restore(cc.storage);
            Ok(Box::new(app))
        }),
    )
}
