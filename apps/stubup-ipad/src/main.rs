//! StubUp for iPad.
//!
//! The same takeoff window as the desktop app, set up as a tablet: files live in the app's own
//! folder (which the Files app shows), drawings are brought into it with the system's picker
//! and exports handed on with its sharing sheet; things are sized for fingers; an Apple Pencil draws while fingers move the sheet; and what needs
//! another program or window (Claude Code, the popped-out list) is left out.
//!
//! On a desktop this runs in a window the size of an iPad, to try the tablet behaviour with a
//! mouse: `stubup-ipad [--folder <dir>] [--phone]`. The folder is `~/StubUp-iPad` unless
//! given; `--phone` makes the window the size of an iPhone, where the layout is a phone's.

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

/// Where what is remembered between runs is kept: out of sight of the Files app.
fn settings() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    if cfg!(target_os = "ios") {
        home.join("Library")
            .join("Application Support")
            .join("settings.json")
    } else {
        home.join(".stubup").join("ipad-settings.json")
    }
}

/// Warnings and errors from the window and graphics libraries, written to the console.
/// On an iPad the app cannot hand an error back when it fails to start, so this is the only
/// place the reason is told.
struct Console;

impl log::Log for Console {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() -> eframe::Result {
    if log::set_logger(&Console).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    #[cfg(target_os = "ios")]
    stubup_uikit::register();
    let folder = folder();
    // An 11-inch iPad on its side, in points; with `--phone`, a phone held upright.
    let phone = std::env::args_os().any(|a| a == "--phone");
    let viewport = egui::ViewportBuilder::default()
        .with_title("StubUp for iPad")
        .with_inner_size(if phone {
            [390.0, 844.0]
        } else {
            [1194.0, 834.0]
        })
        .with_min_inner_size([320.0, 480.0]);
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // The graphics set-up asks for the usual limits and is refused outright when the device
    // has less of any one (the iPad Simulator carries 15 values between shader stages, not
    // 16). Ask for the usual, or for what the device has where that is less.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut descriptor = usual(adapter);
            descriptor.required_limits = descriptor
                .required_limits
                .or_worse_values_from(&adapter.limits());
            descriptor
        });
    }
    eframe::run_native(
        "stubup-ipad",
        options,
        Box::new(move |cc| {
            let _ = std::fs::create_dir_all(&folder);
            let mut app = App::new();
            app.platform = Platform::tablet(folder);
            app.set_context(&cc.egui_ctx);
            // The system's own picker and sharing, where there is one to ask: an iPad. In a
            // window on a desktop, the app's own browser over its folder stands in.
            #[cfg(target_os = "ios")]
            {
                app.system = stubup_uikit::system(cc, &cc.egui_ctx);
            }
            // The window's usual store has nowhere to keep things on an iPad.
            app.keep_settings_in(settings());
            Ok(Box::new(app))
        }),
    )
}
