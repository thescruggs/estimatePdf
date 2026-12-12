//! How much of the screen's edges the iPad draws over: the status bar at the top, the home
//! indicator at the bottom.
//!
//! The window library asks this only when the window is resized or comes to the front, and at
//! the start it can ask before the window is on the screen and be told nothing: the toolbar
//! was then drawn under the status bar until the iPad was turned. So the app asks before
//! every frame.

#![allow(unsafe_code)]

use objc2::{ClassType, rc::Retained};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol};
use objc2_ui_kit::{UIApplication, UISceneActivationState, UIWindowScene};

/// Top, right, bottom, left, in points. `None` while no window is on the screen.
pub fn edges() -> Option<[f32; 4]> {
    let main = MainThreadMarker::new()?;
    let app = UIApplication::sharedApplication(main);
    // SAFETY: on the main thread (checked above), these read properties of UIKit's own
    // objects; a scene is treated as a window scene only once its class says it is one.
    unsafe {
        for scene in app.connectedScenes() {
            if scene.isKindOfClass(UIWindowScene::class())
                && matches!(
                    scene.activationState(),
                    UISceneActivationState::ForegroundActive
                        | UISceneActivationState::ForegroundInactive
                )
            {
                let scene = Retained::cast_unchecked::<UIWindowScene>(scene.clone());
                let window = scene
                    .keyWindow()
                    .or_else(|| scene.windows().iter().next())?;
                let insets = window.safeAreaInsets();
                return Some([
                    insets.top as f32,
                    insets.right as f32,
                    insets.bottom as f32,
                    insets.left as f32,
                ]);
            }
        }
    }
    None
}
