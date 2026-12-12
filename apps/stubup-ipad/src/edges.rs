//! How much of the screen's edges the iPad draws over: the status bar at the top, the home
//! indicator at the bottom.
//!
//! The window library asks this only when the window is resized or comes to the front, and at
//! the start it can ask before the window is on the screen and be told nothing: the toolbar
//! was then drawn under the status bar until the iPad was turned. So the app asks before
//! every frame: the view the window is drawn in, and failing that the window in front.

#![allow(unsafe_code)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use objc2::{ClassType, rc::Retained};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol};
use objc2_ui_kit::{UIApplication, UIEdgeInsets, UISceneActivationState, UIView, UIWindowScene};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The view the app draws in, as the window library gave it: it lasts as long as the app.
static VIEW: AtomicUsize = AtomicUsize::new(0);
/// What was last said on the console, so each change is said once.
static SAID: Mutex<String> = Mutex::new(String::new());

/// Remember the view the app is drawn in.
pub fn window(of: &impl HasWindowHandle) {
    if let Ok(handle) = of.window_handle()
        && let RawWindowHandle::UiKit(handle) = handle.as_raw()
    {
        VIEW.store(handle.ui_view.as_ptr() as usize, Ordering::Relaxed);
    }
}

fn sides(insets: UIEdgeInsets) -> [f32; 4] {
    [
        insets.top as f32,
        insets.right as f32,
        insets.bottom as f32,
        insets.left as f32,
    ]
}

/// Top, right, bottom, left, in points. `None` while nothing is known.
pub fn edges() -> Option<[f32; 4]> {
    let main = MainThreadMarker::new()?;
    let mut told = String::new();
    let mut found: Option<[f32; 4]> = None;
    let mut take = |from: [f32; 4]| {
        let so_far = found.unwrap_or([0.0; 4]);
        found = Some(std::array::from_fn(|i| so_far[i].max(from[i])));
    };
    // SAFETY: on the main thread (checked above), these read properties of UIKit's own
    // objects. The view is the one the window library made and keeps for the app's life; a
    // scene is treated as a window scene only once its class says it is one.
    unsafe {
        let view = VIEW.load(Ordering::Relaxed) as *const UIView;
        if let Some(view) = view.as_ref() {
            let of_view = sides(view.safeAreaInsets());
            told += &format!("view {of_view:?}");
            take(of_view);
            if let Some(window) = view.window() {
                let of_window = sides(window.safeAreaInsets());
                told += &format!(" its window {of_window:?}");
                take(of_window);
            } else {
                told += " in no window";
            }
        } else {
            told += "no view";
        }
        let app = UIApplication::sharedApplication(main);
        for scene in app.connectedScenes() {
            let state = scene.activationState();
            told += &format!("; scene {}", state.0);
            if scene.isKindOfClass(UIWindowScene::class())
                && matches!(
                    state,
                    UISceneActivationState::ForegroundActive
                        | UISceneActivationState::ForegroundInactive
                )
            {
                let scene = Retained::cast_unchecked::<UIWindowScene>(scene.clone());
                told += &format!(" with {} windows", scene.windows().len());
                if let Some(window) = scene.keyWindow() {
                    let of_key = sides(window.safeAreaInsets());
                    told += &format!(", key {of_key:?}");
                    take(of_key);
                }
            }
        }
    }
    if let Ok(mut said) = SAID.lock()
        && *said != told
    {
        eprintln!("screen edges: {told} -> {found:?}");
        *said = told;
    }
    found
}
