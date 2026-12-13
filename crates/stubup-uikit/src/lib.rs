//! What an iPad's or iPhone's own system offers the app, which the window library does not
//! reach: its file picker (iCloud Drive, other apps' folders), its sheet for handing files to
//! other apps, the pencil's tap, files sent by other apps, and the scene the window is shown
//! in.
//!
//! Everything here is said to UIKit by name, at run time. Nothing of it can be tried without
//! an iPad or the Simulator: on any other system this crate is empty.

#![cfg(target_os = "ios")]

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Mutex;

use block2::{Block, StackBlock};
use estimate_app::files::{Event, Pick, System};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSSet, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

// The kinds of file (`UTType`) are in a framework nothing else here brings in.
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

/// The name the system knows a takeoff's kind of file by: declared in Info.plist.
pub const TAKEOFF_TYPE: &str = "org.thescruggs.stubup.takeoff";

/// What has happened that the app has not been told yet, and the way to wake it.
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WAKE: Mutex<Option<egui::Context>> = Mutex::new(None);

fn tell(event: Event) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(event);
    }
    if let Ok(wake) = WAKE.lock()
        && let Some(ctx) = wake.as_ref()
    {
        ctx.request_repaint();
    }
}

thread_local! {
    /// The window's view and its controller, and the scene the system shows windows in.
    static VIEW: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static CONTROLLER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static SCENE: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    /// The window is in the scene.
    static ATTACHED: Cell<bool> = const { Cell::new(false) };
    /// Told what the picker and the pencil do. They hold it weakly: it is kept here.
    static HELPER: RefCell<Option<Retained<Helper>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StubUpHelper"]
    struct Helper;

    impl Helper {
        /// The picker was answered. The files are copies, in a folder of the app's.
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &AnyObject, urls: &NSArray<NSURL>) {
            let files = urls
                .iter()
                .filter_map(|url| url.path())
                .map(|path| PathBuf::from(path.to_string()))
                .collect();
            tell(Event::Picked(files));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &AnyObject) {
            tell(Event::Picked(Vec::new()));
        }

        /// The pencil was tapped twice on its side (as told before iPadOS 17.5).
        #[unsafe(method(pencilInteractionDidTap:))]
        fn pencil_tapped(&self, _interaction: &AnyObject) {
            pencil();
        }

        /// The same, as told since iPadOS 17.5.
        #[unsafe(method(pencilInteraction:didReceiveTap:))]
        fn pencil_tap(&self, _interaction: &AnyObject, _tap: &AnyObject) {
            pencil();
        }
    }

    unsafe impl NSObjectProtocol for Helper {}
);

/// The pencil's tap, unless the user has set it to do nothing (Settings ▸ Apple Pencil).
fn pencil() {
    // 0 is "ignore"; every other choice changes what is in hand.
    let action: isize = unsafe { msg_send![class!(UIPencilInteraction), preferredTapAction] };
    if action != 0 {
        tell(Event::PencilTap);
    }
}

define_class!(
    // SAFETY: as above.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StubUpSceneDelegate"]
    struct SceneDelegate;

    impl SceneDelegate {
        /// The system has a scene for the app's window. Named in Info.plist, so the system
        /// makes one of these itself.
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn connected(&self, scene: &AnyObject, _session: &AnyObject, options: &AnyObject) {
            // SAFETY: the system keeps the scene alive at least as long as it is told of.
            let scene = unsafe { Retained::retain(std::ptr::from_ref(scene).cast_mut()) };
            SCENE.with(|s| *s.borrow_mut() = scene);
            attach();
            // Files the app was started to open.
            let contexts: Option<Retained<NSSet<AnyObject>>> =
                unsafe { msg_send![options, URLContexts] };
            if let Some(contexts) = contexts {
                opened(&contexts);
            }
        }

        /// Another app sent files while this one was running.
        #[unsafe(method(scene:openURLContexts:))]
        fn open(&self, _scene: &AnyObject, contexts: &NSSet<AnyObject>) {
            opened(contexts);
        }
    }

    unsafe impl NSObjectProtocol for SceneDelegate {}
);

/// Put the window in the scene, once both are there. The window library makes its window
/// without one (it predates scenes), and a system that asks for scenes shows nothing of a
/// window that is in none.
fn attach() {
    if ATTACHED.get() {
        return;
    }
    let (Some(view), Some(scene)) = (
        VIEW.with(|v| v.borrow().clone()),
        SCENE.with(|s| s.borrow().clone()),
    ) else {
        return;
    };
    let window: Option<Retained<AnyObject>> = unsafe { msg_send![&*view, window] };
    let Some(window) = window else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*window, setWindowScene: &*scene];
        let _: () = msg_send![&*window, makeKeyAndVisible];
    }
    ATTACHED.set(true);
}

/// Take in the files another app sent: a copy of each, since the file itself is the other
/// app's and may not be there to read later.
fn opened(contexts: &NSSet<AnyObject>) {
    let mut files = Vec::new();
    for context in contexts.iter() {
        let url: Option<Retained<NSURL>> = unsafe { msg_send![&*context, URL] };
        if let Some(url) = url
            && let Some(copy) = copy_in(&url)
        {
            files.push(copy);
        }
    }
    if !files.is_empty() {
        tell(Event::Opened(files));
    }
}

/// Copy a file from wherever the system says it is into a folder where nothing is kept. The
/// system is asked to let it be read (it may be another app's) and to fetch it first (it may
/// be in iCloud and not on this device).
fn copy_in(url: &NSURL) -> Option<PathBuf> {
    let inbox = std::env::temp_dir().join("StubUp inbox");
    std::fs::create_dir_all(&inbox).ok()?;
    let name = PathBuf::from(url.path()?.to_string())
        .file_name()?
        .to_owned();
    let to = inbox.join(name);
    let _ = std::fs::remove_file(&to);
    let scoped: bool = unsafe { msg_send![url, startAccessingSecurityScopedResource] };
    let copied = Rc::new(Cell::new(false));
    let (done, target) = (copied.clone(), to.clone());
    let read = StackBlock::new(move |at: NonNull<NSURL>| {
        // SAFETY: the system hands the block a URL that lasts while it runs.
        let at = unsafe { at.as_ref() };
        if let Some(path) = at.path() {
            done.set(std::fs::copy(path.to_string(), &target).is_ok());
        }
    });
    unsafe {
        let coordinator: Retained<AnyObject> = msg_send![class!(NSFileCoordinator), new];
        let _: () = msg_send![
            &*coordinator,
            coordinateReadingItemAtURL: url,
            options: 0usize,
            error: std::ptr::null_mut::<*mut AnyObject>(),
            byAccessor: &*read,
        ];
        if scoped {
            let _: () = msg_send![url, stopAccessingSecurityScopedResource];
        }
    }
    copied.get().then_some(to)
}

/// The view controller on top: the window's own, or what it is showing over itself.
fn presenter() -> Option<Retained<AnyObject>> {
    let mut top = CONTROLLER.with(|c| c.borrow().clone())?;
    loop {
        let over: Option<Retained<AnyObject>> =
            unsafe { msg_send![&*top, presentedViewController] };
        match over {
            Some(over) => top = over,
            None => return Some(top),
        }
    }
}

fn present(sheet: &AnyObject) -> bool {
    let Some(presenter) = presenter() else {
        return false;
    };
    unsafe {
        let _: () = msg_send![
            &*presenter,
            presentViewController: sheet,
            animated: true,
            completion: None::<&Block<dyn Fn()>>,
        ];
    }
    true
}

/// A kind of file, by the name the system knows it by; `None` if it knows none of that name.
fn file_type(identifier: &str) -> Option<Retained<AnyObject>> {
    let identifier = NSString::from_str(identifier);
    unsafe { msg_send![class!(UTType), typeWithIdentifier: &*identifier] }
}

struct Ios;

impl System for Ios {
    fn pick(&self, what: Pick) {
        let identifiers: &[&str] = match what {
            Pick::Drawings | Pick::Drawing => &["com.adobe.pdf"],
            Pick::Takeoff => &[TAKEOFF_TYPE, "public.json"],
        };
        let types: Vec<Retained<AnyObject>> =
            identifiers.iter().filter_map(|i| file_type(i)).collect();
        let shown = MainThreadMarker::new().is_some() && !types.is_empty() && {
            let types = NSArray::from_retained_slice(&types);
            unsafe {
                let picker: Allocated<AnyObject> =
                    msg_send![class!(UIDocumentPickerViewController), alloc];
                // Copies: the app keeps its drawings in its own folder, where they are
                // still there the next time whatever becomes of the original.
                let picker: Retained<AnyObject> =
                    msg_send![picker, initForOpeningContentTypes: &*types, asCopy: true];
                let _: () = msg_send![&*picker, setAllowsMultipleSelection: what == Pick::Drawings];
                HELPER.with(|h| {
                    if let Some(helper) = h.borrow().as_ref() {
                        let _: () = msg_send![&*picker, setDelegate: &**helper];
                    }
                });
                present(&picker)
            }
        };
        if !shown {
            // The question is over, so the next answer is not taken for this one.
            tell(Event::Picked(Vec::new()));
        }
    }

    fn share(&self, files: &[PathBuf], from: egui::Rect) {
        if MainThreadMarker::new().is_none() || files.is_empty() {
            return;
        }
        let urls: Vec<Retained<NSURL>> = files.iter().map(|f| file_url(f)).collect();
        let items = NSArray::from_retained_slice(&urls);
        unsafe {
            let sheet: Allocated<AnyObject> = msg_send![class!(UIActivityViewController), alloc];
            let sheet: Retained<AnyObject> = msg_send![
                sheet,
                initWithActivityItems: &*items,
                applicationActivities: None::<&NSArray<AnyObject>>,
            ];
            // On an iPad the sheet comes out of the place that was pressed, and must be
            // told where that is.
            let popover: Option<Retained<AnyObject>> =
                msg_send![&*sheet, popoverPresentationController];
            if let (Some(popover), Some(view)) = (popover, VIEW.with(|v| v.borrow().clone())) {
                let from = if from.is_finite() && from.is_positive() {
                    from
                } else {
                    egui::Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(1.0, 1.0))
                };
                let rect = CGRect {
                    origin: CGPoint {
                        x: f64::from(from.min.x),
                        y: f64::from(from.min.y),
                    },
                    size: CGSize {
                        width: f64::from(from.width()),
                        height: f64::from(from.height()),
                    },
                };
                let _: () = msg_send![&*popover, setSourceView: &*view];
                let _: () = msg_send![&*popover, setSourceRect: rect];
            }
            present(&sheet);
        }
    }

    fn events(&self) -> Vec<Event> {
        // The scene may have come before the window was in its view.
        attach();
        self.try_out();
        EVENTS
            .lock()
            .map(|mut events| std::mem::take(&mut *events))
            .unwrap_or_default()
    }
}

impl Ios {
    /// For trying the app where nothing can touch the screen (the Simulator, run by a
    /// script): with `STUBUP_TRY` set to `pick` or `share`, the picker or the sharing sheet
    /// is brought up by itself a few seconds after the app starts, to be seen in a picture
    /// of the screen.
    fn try_out(&self) {
        thread_local! {
            static STARTED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
            static DONE: Cell<bool> = const { Cell::new(false) };
        }
        if DONE.get() {
            return;
        }
        let Some(what) = std::env::var_os("STUBUP_TRY") else {
            DONE.set(true);
            return;
        };
        let started = STARTED.get().unwrap_or_else(std::time::Instant::now);
        STARTED.set(Some(started));
        if started.elapsed().as_secs() < 5 {
            if let Ok(wake) = WAKE.lock()
                && let Some(ctx) = wake.as_ref()
            {
                ctx.request_repaint_after_secs(0.5);
            }
            return;
        }
        DONE.set(true);
        if what == "pick" {
            self.pick(Pick::Drawings);
        } else if what == "share" {
            let file = std::env::temp_dir().join("StubUp try.csv");
            if std::fs::write(&file, "Item,Qty\nTry,1\n").is_ok() {
                self.share(&[file], egui::Rect::NOTHING);
            }
        }
    }
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

/// Make known to the system what it will ask for by name. Before the window is made: the
/// system looks for the scene's delegate as the app starts.
pub fn register() {
    let _ = SceneDelegate::class();
    let _ = Helper::class();
}

/// The system's picker, sharing and pencil for the window `window` is of. `ctx` is woken
/// when the system has something to tell.
pub fn system(window: &impl HasWindowHandle, ctx: &egui::Context) -> Option<Box<dyn System>> {
    let mtm = MainThreadMarker::new()?;
    let RawWindowHandle::UiKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the window library's view and its controller, alive as long as its window,
    // which is as long as the app.
    let view = unsafe { Retained::retain(handle.ui_view.as_ptr().cast::<AnyObject>()) }?;
    let controller = handle
        .ui_view_controller
        .and_then(|c| unsafe { Retained::retain(c.as_ptr().cast::<AnyObject>()) });
    if let Ok(mut wake) = WAKE.lock() {
        *wake = Some(ctx.clone());
    }
    let helper: Retained<Helper> = unsafe { msg_send![Helper::alloc(mtm), init] };
    unsafe {
        // The pencil's tap is told to the view it is over.
        let pencil: Retained<AnyObject> = msg_send![class!(UIPencilInteraction), new];
        let _: () = msg_send![&*pencil, setDelegate: &*helper];
        let _: () = msg_send![&*view, addInteraction: &*pencil];
    }
    HELPER.with(|h| *h.borrow_mut() = Some(helper));
    VIEW.with(|v| *v.borrow_mut() = Some(view));
    CONTROLLER.with(|c| *c.borrow_mut() = controller);
    attach();
    Some(Box::new(Ios))
}
