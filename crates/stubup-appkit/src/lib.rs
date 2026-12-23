//! What a Mac's own system tells an app that the window library does not pass on: files
//! opened from Finder (double-clicked, "Open With", dropped on the Dock icon), and being
//! asked to quit (Cmd+Q, the Dock's menu, logging out).
//!
//! The system tells both to the application's delegate. The window library has a delegate of
//! its own, insists on it, and answers neither: so the two methods are added to its class
//! while the program runs, just before the system would first use them.
//!
//! On any other system this crate is empty.

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSDictionary, NSNotification, NSString, NSURL};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSApplicationWillFinishLaunchingNotification: &'static NSString;
}

/// Files the system has asked for that the app has not taken yet.
static FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Something would be lost by quitting now.
static UNSAVED: AtomicBool = AtomicBool::new(false);
/// The system asked the app to quit and was told to wait.
static QUIT: AtomicBool = AtomicBool::new(false);
type Wake = Box<dyn Fn() + Send>;
/// The way to have the app look here.
static WAKE: Mutex<Option<Wake>> = Mutex::new(None);

fn wake() {
    if let Ok(wake) = WAKE.lock()
        && let Some(wake) = wake.as_ref()
    {
        wake();
    }
}

/// `application:openURLs:`. When a double-click starts the app this comes before there is a
/// window, so the files wait to be taken.
extern "C-unwind" fn open_urls(
    _this: &AnyObject,
    _cmd: Sel,
    _app: *mut AnyObject,
    urls: &NSArray<NSURL>,
) {
    let files: Vec<PathBuf> = urls
        .iter()
        .filter(|url| url.isFileURL())
        .filter_map(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect();
    if let Ok(mut waiting) = FILES.lock() {
        waiting.extend(files);
    }
    wake();
}

/// `applicationShouldTerminate:`. Without it the system ends the program there and then, and
/// the window is never asked whether it may close.
extern "C-unwind" fn should_terminate(_this: &AnyObject, _cmd: Sel, app: *mut AnyObject) -> usize {
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    if !UNSAVED.load(Ordering::Relaxed) {
        return NOW;
    }
    // It can be asked from the Dock while it is hidden or behind other apps, and what it has
    // to ask is to be seen.
    // SAFETY: the application itself (or null, which is passed over), on the main thread.
    if let Some(app) = unsafe { app.as_ref() } {
        let _: () = unsafe { msg_send![app, unhide: None::<&AnyObject>] };
        let _: () = unsafe { msg_send![app, activateIgnoringOtherApps: true] };
    }
    QUIT.store(true, Ordering::Relaxed);
    wake();
    CANCEL
}

/// Add the two methods to a delegate's class. One the class has already is left as it is.
fn teach(class: &AnyClass) {
    let class = std::ptr::from_ref(class).cast_mut();
    // SAFETY: each function takes and returns what its encoding says (`v@:@@` and `Q@:@`),
    // which is what AppKit calls it with. An `Imp` stands for a function of any kind.
    let added = unsafe {
        let open = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, &NSArray<NSURL>),
            Imp,
        >(open_urls);
        let quit = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize,
            Imp,
        >(should_terminate);
        [
            objc2::ffi::class_addMethod(
                class,
                sel!(application:openURLs:),
                open,
                c"v@:@@".as_ptr(),
            ),
            objc2::ffi::class_addMethod(
                class,
                sel!(applicationShouldTerminate:),
                quit,
                c"Q@:@".as_ptr(),
            ),
        ]
    };
    if added.iter().any(|a| !a.as_bool()) {
        eprintln!("StubUp: the window library now answers the system itself; see stubup-appkit");
    }
}

/// The app is about to finish starting: the window library's delegate is in place, and the
/// files the app was started to open are told next.
fn starting() {
    // SAFETY: plain calls to AppKit, on the main thread, where this notification is posted.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let delegate: Option<Retained<AnyObject>> = msg_send![&*app, delegate];
        let Some(delegate) = delegate else {
            return;
        };
        teach(delegate.class());
        // Set again: the application may have noted what it answers when it was first set.
        let _: () = msg_send![&*app, setDelegate: &*delegate];
    }
}

/// Listen to the system. On the main thread, before the window library starts.
pub fn register() {
    // SAFETY: plain calls to Foundation with arguments of the kinds it asks for.
    unsafe {
        // The system takes file names on the command line for files to open, and would tell
        // of them too. The app reads its command line itself.
        let key = NSString::from_str("NSTreatUnknownArgumentsAsOpen");
        let no = NSString::from_str("NO");
        let usual = NSDictionary::from_slices(&[&*key], &[&*no]);
        let defaults: Retained<AnyObject> = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let _: () = msg_send![&*defaults, registerDefaults: &*usual];

        let block = RcBlock::new(|_: NonNull<NSNotification>| starting());
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        // The center keeps the observer, for as long as the program runs.
        let _observer: Retained<AnyObject> = msg_send![
            &*center,
            addObserverForName: NSApplicationWillFinishLaunchingNotification,
            object: None::<&AnyObject>,
            queue: None::<&AnyObject>,
            usingBlock: &*block,
        ];
    }
}

/// Have `wake` called when there is something new to ask for here. It may be called at any
/// time, also while the app is busy, so it should only see to it that the app looks soon.
pub fn on_news(wake: impl Fn() + Send + 'static) {
    if let Ok(mut held) = WAKE.lock() {
        *held = Some(Box::new(wake));
    }
}

/// The files the system has asked for since this was last called.
pub fn take_files() -> Vec<PathBuf> {
    FILES
        .lock()
        .map(|mut files| std::mem::take(&mut *files))
        .unwrap_or_default()
}

/// Say whether something would be lost by quitting now. While it would, the system is told
/// to wait and [`take_quit`] says that it asked.
pub fn set_unsaved(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Relaxed);
}

/// Whether the system has asked the app to quit, and was told to wait, since this was last
/// called.
pub fn take_quit() -> bool {
    QUIT.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::runtime::NSObject;
    use objc2::{ClassType, define_class};
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and this one has no `Drop`.
        #[unsafe(super(NSObject))]
        #[name = "StubUpTestDelegate"]
        struct Delegate;
    );

    /// A delegate that answers neither, as the window library's: once taught, what the
    /// system says to it comes out here. One test, since what is told is kept in one place.
    #[test]
    fn a_taught_delegate_passes_on_files_and_quitting() {
        teach(Delegate::class());
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::class(), new] };
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        on_news(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let nobody = None::<&AnyObject>;

        let path = "/tmp/Bob's job/É-101 #2.pdf";
        let urls = NSArray::from_retained_slice(&[
            NSURL::URLWithString(&NSString::from_str(
                "file:///tmp/Bob's%20job/%C3%89-101%20%232.pdf",
            ))
            .unwrap(),
            NSURL::URLWithString(&NSString::from_str("https://example.com/a.pdf")).unwrap(),
        ]);
        let _: () = unsafe { msg_send![&*delegate, application: nobody, openURLs: &*urls] };
        // The page on the web is no file.
        assert_eq!(take_files(), [PathBuf::from(path)]);
        assert!(take_files().is_empty());
        assert_eq!(woken.load(Ordering::Relaxed), 1);

        // Nothing to lose: it may quit.
        let quit =
            || -> usize { unsafe { msg_send![&*delegate, applicationShouldTerminate: nobody] } };
        assert_eq!(quit(), 1);
        assert!(!take_quit());
        set_unsaved(true);
        assert_eq!(quit(), 0);
        assert!(take_quit());
        assert!(!take_quit());
        assert_eq!(woken.load(Ordering::Relaxed), 2);
    }
}
