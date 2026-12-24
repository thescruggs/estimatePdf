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

use block2::{Block, RcBlock, StackBlock};
use estimate_app::files::{Event, Pick, System};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, NSObject, NSObjectProtocol};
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
/// The app's folder in iCloud Drive, once the system has said where it is.
static CLOUD: Mutex<Option<PathBuf>> = Mutex::new(None);

fn wake() {
    if let Ok(wake) = WAKE.lock()
        && let Some(ctx) = wake.as_ref()
    {
        ctx.request_repaint();
    }
}

/// Ask the system where the app's folder in iCloud Drive is. It can take its time, so this
/// is for a thread of its own. Nothing comes of it where the app has not been given iCloud
/// (its entitlements, from the provisioning profile) or the user is not signed in.
fn find_cloud() {
    objc2::rc::autoreleasepool(|_| {
        let folder = unsafe {
            let manager: Retained<AnyObject> = msg_send![class!(NSFileManager), defaultManager];
            let container: Option<Retained<NSURL>> = msg_send![
                &*manager,
                URLForUbiquityContainerIdentifier: None::<&NSString>,
            ];
            container.and_then(|url| url.path())
        };
        let Some(folder) = folder else {
            return;
        };
        // What is in its Documents is what the Files app shows under the app's name.
        let folder = PathBuf::from(folder.to_string()).join("Documents");
        if std::fs::create_dir_all(&folder).is_ok()
            && let Ok(mut cloud) = CLOUD.lock()
        {
            *cloud = Some(folder);
        }
    });
    wake();
}

/// Have what a folder in iCloud Drive holds but this device does not yet have fetched: such
/// a file is there as `.name.icloud` until it is.
fn fetch(dir: &Path, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if depth < 4 && !name.starts_with('.') {
                fetch(&path, depth + 1);
            }
        } else if let Some(real) = name
            .strip_prefix('.')
            .and_then(|n| n.strip_suffix(".icloud"))
        {
            let url = file_url(&dir.join(real));
            unsafe {
                let manager: Retained<AnyObject> = msg_send![class!(NSFileManager), defaultManager];
                let _: bool = msg_send![
                    &*manager,
                    startDownloadingUbiquitousItemAtURL: &*url,
                    error: std::ptr::null_mut::<*mut AnyObject>(),
                ];
            }
        }
    }
}

fn tell(event: Event) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(event);
    }
    wake();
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

        /// The pencil was squeezed (one that can be, since iPadOS 17.5).
        #[unsafe(method(pencilInteraction:didReceiveSqueeze:))]
        fn pencil_squeeze(&self, _interaction: &AnyObject, squeeze: &AnyObject) {
            // 2 is "ended": the squeeze was let go.
            let phase: usize = unsafe { msg_send![squeeze, phase] };
            if phase != 2 {
                return;
            }
            // 0 is "ignore", and 6 a shortcut of the system's, which it runs itself.
            let action: isize =
                unsafe { msg_send![class!(UIPencilInteraction), preferredSqueezeAction] };
            if action == 0 || action == 6 {
                return;
            }
            // Where the pencil is held over the view, if it is near enough to be told.
            let pose: Option<Retained<AnyObject>> = unsafe { msg_send![squeeze, hoverPose] };
            let at = pose.map(|pose| {
                let at: CGPoint = unsafe { msg_send![&*pose, location] };
                [at.x as f32, at.y as f32]
            });
            tell(Event::PencilSqueeze(at));
        }

        /// Something is being dragged over the window: whether it is anything for the app.
        #[unsafe(method(dropInteraction:canHandleSession:))]
        fn can_drop(&self, _interaction: &AnyObject, session: &AnyObject) -> bool {
            let kinds = strings(DROPPED);
            unsafe { msg_send![session, hasItemsConformingToTypeIdentifiers: &*kinds] }
        }

        /// What letting go here would do: a copy is taken.
        #[unsafe(method_id(dropInteraction:sessionDidUpdate:))]
        fn drop_proposal(&self, _interaction: &AnyObject, _session: &AnyObject) -> Retained<AnyObject> {
            // 2 is "copy".
            unsafe {
                let proposal: Allocated<AnyObject> = msg_send![class!(UIDropProposal), alloc];
                msg_send![proposal, initWithDropOperation: 2usize]
            }
        }

        /// PDFs or takeoffs were dropped on the window, from Files or another app beside it.
        #[unsafe(method(dropInteraction:performDrop:))]
        fn dropped(&self, _interaction: &AnyObject, session: &AnyObject) {
            let items: Retained<NSArray<AnyObject>> = unsafe { msg_send![session, items] };
            for item in items.iter() {
                let provider: Retained<AnyObject> = unsafe { msg_send![&*item, itemProvider] };
                let kind = DROPPED.iter().find(|kind| {
                    let kind = NSString::from_str(kind);
                    unsafe { msg_send![&*provider, hasItemConformingToTypeIdentifier: &*kind] }
                });
                let Some(kind) = kind else {
                    continue;
                };
                // The file is handed over later, on a thread of the system's, and is gone
                // when the block returns: it is copied there and then.
                let taken = RcBlock::new(|url: *mut NSURL, _error: *mut AnyObject| {
                    // SAFETY: the system's URL, or null, for as long as the block runs.
                    if let Some(url) = unsafe { url.as_ref() }
                        && let Some(copy) = copy_plain(url)
                    {
                        tell(Event::Opened(vec![copy]));
                    }
                });
                let kind = NSString::from_str(kind);
                let _progress: Option<Retained<AnyObject>> = unsafe {
                    msg_send![
                        &*provider,
                        loadFileRepresentationForTypeIdentifier: &*kind,
                        completionHandler: &*taken,
                    ]
                };
            }
        }
    }

    unsafe impl NSObjectProtocol for Helper {}
);

/// The kinds of file that can be dropped on the window: PDFs and takeoffs.
const DROPPED: &[&str] = &["com.adobe.pdf", TAKEOFF_TYPE, "public.json"];

fn strings(all: &[&str]) -> Retained<NSArray<NSString>> {
    let all: Vec<Retained<NSString>> = all.iter().map(|s| NSString::from_str(s)).collect();
    NSArray::from_retained_slice(&all)
}

/// Where copies of what the system hands over are put until the app moves them into its
/// folder. Nothing is kept here.
fn inbox(name: &std::ffi::OsStr) -> Option<PathBuf> {
    let inbox = std::env::temp_dir().join("StubUp inbox");
    std::fs::create_dir_all(&inbox).ok()?;
    let to = inbox.join(name);
    let _ = std::fs::remove_file(&to);
    Some(to)
}

/// Copy a file the system has made ready to be read as it is.
fn copy_plain(url: &NSURL) -> Option<PathBuf> {
    let from = PathBuf::from(url.path()?.to_string());
    let to = inbox(from.file_name()?)?;
    std::fs::copy(&from, &to).ok()?;
    Some(to)
}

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
    let Some(scene) = SCENE.with(|s| s.borrow().clone()) else {
        return;
    };
    // The window the view is in; or, before the app has been handed its view, the window
    // the library made key.
    let window: Option<Retained<AnyObject>> = match VIEW.with(|v| v.borrow().clone()) {
        Some(view) => unsafe { msg_send![&*view, window] },
        None => None,
    };
    let window = window.or_else(|| unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        msg_send![&*app, keyWindow]
    });
    let Some(window) = window else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*window, setWindowScene: &*scene];
        let _: () = msg_send![&*window, makeKeyAndVisible];
    }
    ATTACHED.set(true);
    wake();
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
    let to = inbox(PathBuf::from(url.path()?.to_string()).file_name()?)?;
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
            // A phone shows its own sheet from the bottom, and is told nothing.
            let device: Retained<AnyObject> = msg_send![class!(UIDevice), currentDevice];
            let idiom: isize = msg_send![&*device, userInterfaceIdiom];
            let phone = idiom == 0;
            if !phone
                && let (Some(popover), Some(view)) = (popover, VIEW.with(|v| v.borrow().clone()))
            {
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

    fn cloud(&self) -> Option<PathBuf> {
        CLOUD.lock().ok()?.clone()
    }

    fn fetch(&self, folder: &Path) {
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            objc2::rc::autoreleasepool(|_| fetch(&folder, 0));
            wake();
        });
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
    // The system refuses a scene delegate whose class does not say it is one, and may ask
    // the same of the others: each class is marked with the protocols it answers to.
    conform(
        SceneDelegate::class(),
        &[c"UISceneDelegate", c"UIWindowSceneDelegate"],
    );
    conform(
        Helper::class(),
        &[
            c"UIDocumentPickerDelegate",
            c"UIPencilInteractionDelegate",
            c"UIDropInteractionDelegate",
        ],
    );
}

/// Say that a class answers to protocols of the system's, by name. One the system does not
/// know by that name is passed over.
fn conform(class: &AnyClass, protocols: &[&std::ffi::CStr]) {
    for name in protocols {
        if let Some(protocol) = AnyProtocol::get(name) {
            // SAFETY: a class of this crate's own making, before anything is made of it.
            unsafe {
                objc2::ffi::class_addProtocol(std::ptr::from_ref(class).cast_mut(), protocol);
            }
        }
    }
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
        // And so is what is dragged in and let go.
        let drop: Allocated<AnyObject> = msg_send![class!(UIDropInteraction), alloc];
        let drop: Retained<AnyObject> = msg_send![drop, initWithDelegate: &*helper];
        let _: () = msg_send![&*view, addInteraction: &*drop];
    }
    HELPER.with(|h| *h.borrow_mut() = Some(helper));
    VIEW.with(|v| *v.borrow_mut() = Some(view));
    CONTROLLER.with(|c| *c.borrow_mut() = controller);
    attach();
    std::thread::spawn(find_cloud);
    Some(Box::new(Ios))
}
