//! The StubUp viewer. Usage: `estimate-app [job.json] [drawings.pdf…]`

// Release builds on Windows are GUI programs, so no console window opens beside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use std::path::PathBuf;

use estimate_app::App;

fn main() -> eframe::Result {
    // Started by Claude Code as the assistant's tool server: pass its messages to the window
    // that is already open, and show nothing.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == estimate_app::ai::BRIDGE_FLAG)
    {
        if let Err(e) = estimate_app::ai::bridge() {
            eprintln!("stubup tool bridge: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let viewport = egui::ViewportBuilder::default()
        .with_title("StubUp")
        .with_inner_size([1500.0, 950.0])
        .with_min_inner_size([900.0, 600.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "estimate-takeoff",
        options,
        Box::new(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            // Claude Code sessions on this computer can find this window from now on.
            app.ai.announce(Some(cc.egui_ctx.clone()));
            let dark = cc
                .storage
                .and_then(|s| s.get_string(estimate_app::DARK_KEY));
            app.set_dark(dark.as_deref() == Some("true"));
            if let Some(keys) = cc
                .storage
                .and_then(|s| s.get_string(estimate_app::KEYS_KEY))
            {
                app.keys = estimate_app::keys::Keys::from_text(&keys);
            }
            let (jobs, drawings): (Vec<PathBuf>, Vec<PathBuf>) = args.into_iter().partition(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            });
            if let Some(job) = jobs.first() {
                app.open_job(job);
            }
            if !drawings.is_empty() {
                app.add_files(&drawings);
            }
            Ok(Box::new(app))
        }),
    )
}
