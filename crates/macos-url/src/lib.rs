//! macOS URL delivery: how a clicked `whatsheaven://` link
//! reaches the app on macOS.
//!
//! The bundle registers both link schemes under
//! `CFBundleURLTypes` (packaging/macos/Info.plist). macOS does
//! not pass such URLs in argv (the delivery the other platforms
//! use); it sends them to the app as a `kAEGetURL` Apple Event,
//! on a cold launch and to the already-running app alike. The
//! pinned framework surface offers no receiver for that event:
//! winit 0.30's own `NSApplicationDelegate` implements only the
//! launch and terminate methods (no `application:openURLs:`),
//! and replacing that delegate would break winit's launch
//! handling, while eframe 0.37 exposes no URL-open hook at all.
//! So this crate registers a handler directly with
//! `NSAppleEventManager`, the route the event manager itself
//! provides for exactly this event. The registration itself
//! happens from an observer for the application-will-finish-
//! launching notification: AppKit installs its own handler for
//! the URL event as part of its launch sequence, and a handler
//! installed after AppKit's supersedes it, while one installed
//! before can be replaced by AppKit's own, so the replacement
//! belongs in the launch notification, the standard mechanism
//! Apple's Cocoa Scripting Guide documents. The observer leaves
//! winit's application delegate untouched.
//!
//! The handler does the minimum: it reads the URL string out
//! of the event, pushes it onto a queue, and wakes the app
//! with a repaint request, so a link that arrives while the
//! window is hidden is drained by the hidden-window pass
//! instead of waiting for the window to be shown. The app
//! drains the queue from its per-frame link poll and feeds
//! every entry through the same `deep_link` parse and
//! validation as an argv-captured link, so a URL that arrives
//! this way is trusted exactly as much as one from argv: not
//! at all, until it parses. A cold launch is covered because
//! the observer is registered in `main` before the event loop
//! starts and the notification fires during launch, before the
//! loop can dispatch any URL event; by the first poll the
//! handler exists and the queue holds the link.
//!
//! This crate exists because the rest of the workspace forbids
//! unsafe code, and the objc2 registration is unsafe at exactly
//! two call sites. That surface lives here, behind the safe
//! [`install_url_handler`] / [`take_urls`] pair, the same
//! arrangement as `crates/camera`.

use std::sync::Mutex;

/// Raw URLs delivered by the operating system and not yet
/// drained by the app. The Apple Event handler runs on the
/// main thread; the app drains from its frame poll on the
/// same thread, so contention is a non-issue, but the queue
/// is a plain mutex all the same: the handler must never
/// block or panic across the FFI boundary.
static QUEUE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Queues one raw URL for the app. Called only by the Apple
/// Event handler; a poisoned lock drops the URL rather than
/// panicking inside a system callback.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn push_url(url: String) {
    if let Ok(mut queue) = QUEUE.lock() {
        queue.push(url);
    }
    // A link can arrive while the window is hidden, when no
    // egui pass runs at all: wake the app, so its hidden-window
    // pass drains the queue instead of waiting for the window
    // to be shown again. The wake runs after the queue lock is
    // released, so a callback that queues (it does not) could
    // never deadlock against the handler.
    if let Some(wake) = REPAINT.lock().ok().and_then(|slot| slot.clone()) {
        wake();
    }
}

/// Wakes the app when a URL is queued. The handler runs outside
/// any egui pass, and a hidden window runs no pass at all until
/// a repaint is requested: without this wake, a link queued
/// while the window sits in the tray waits until the window is
/// shown again. The app registers a repaint request here at
/// startup; the slot stays empty until then, and on platforms
/// without the Apple Event handler the queue is only ever fed
/// by tests.
static REPAINT: Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Registers the wake the URL handler calls after queueing a
/// link. The app passes a repaint request for its own context;
/// passing `None` clears it. Replacing the callback is safe:
/// the handler only ever calls the one installed.
pub fn set_repaint_callback(callback: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
    if let Ok(mut slot) = REPAINT.lock() {
        *slot = callback;
    }
}

/// Drains every queued URL, oldest first. The app calls this
/// from its per-frame link poll; each returned string still
/// goes through the app's full link validation before it can
/// act, exactly like an argv token.
pub fn take_urls() -> Vec<String> {
    QUEUE.lock().map(|mut queue| std::mem::take(&mut *queue)).unwrap_or_default()
}

/// Registers the Apple Event handler for the lifetime of the
/// process. Call once, early in `main`, before the event loop
/// starts: it registers the launch observer, and the handler
/// itself is installed when the launch notification fires. A
/// no-op off macOS, where URLs arrive through argv and the
/// second-instance inbox instead.
pub fn install_url_handler() {
    #[cfg(target_os = "macos")]
    macos::install();
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::rc::Retained;
    use objc2::runtime::NSObjectProtocol;
    use objc2::{define_class, msg_send, sel, AllocAnyThread};
    use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject,
    };

    /// `kInternetEventClass`: the event class of a URL open.
    pub(super) const INTERNET_EVENT_CLASS: u32 = u32::from_be_bytes(*b"GURL");
    /// `kAEGetURL`: the event id of a URL open. It shares the
    /// `GURL` code with its class by design.
    pub(super) const AE_GET_URL: u32 = u32::from_be_bytes(*b"GURL");
    /// `keyDirectObject`: the keyword of the event parameter
    /// that carries the URL string.
    pub(super) const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

    define_class!(
        // The handler is a plain NSObject the event manager
        // messages when a URL arrives. It holds no state: the
        // queue is the crate-level static, so the method only
        // reads its event and pushes.
        #[unsafe(super(NSObject))]
        #[name = "WhatsHeavenURLHandler"]
        #[ivars = ()]
        struct UrlHandler;

        unsafe impl NSObjectProtocol for UrlHandler {}

        impl UrlHandler {
            #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
            #[allow(non_snake_case)]
            fn handleGetURLEvent_withReplyEvent(
                &self,
                event: &NSAppleEventDescriptor,
                _reply: &NSAppleEventDescriptor,
            ) {
                // Never panic across this boundary: a malformed
                // event is dropped, not guessed at. Validation
                // proper is the app's deep_link parser, which
                // every queued string still has to pass.
                if let Some(url) =
                    event.paramDescriptorForKeyword(KEY_DIRECT_OBJECT).and_then(|param| {
                        param.stringValue().map(|text| text.to_string())
                    })
                {
                    super::push_url(url);
                }
            }
        }
    );

    impl UrlHandler {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: NSObject init on a freshly allocated
            // instance of our own class.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Registers the launch observer: the URL handler is
    /// installed when the application-will-finish-launching
    /// notification fires, not here. AppKit installs its own
    /// handler for the URL event as part of its launch
    /// sequence, and a handler installed after AppKit's
    /// supersedes it, while one installed before can be
    /// replaced by AppKit's own, so the replacement belongs
    /// in the launch notification (see the crate docs). The
    /// observer token is leaked, like the handler below: the
    /// registration lives for the process. The notification
    /// fires on the main thread during launch, before the
    /// event loop dispatches any URL event.
    pub(super) fn install() {
        let block = block2::RcBlock::new(|_notification: std::ptr::NonNull<NSNotification>| {
            install_handler();
        });
        // SAFETY: the name is AppKit's published launch
        // notification, the object is nil (any sender posts
        // it), and the queue is nil, so the block runs
        // synchronously on the posting thread.
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationWillFinishLaunchingNotification),
                None,
                None,
                &block,
            )
        };
        std::mem::forget(observer);
    }

    /// Installs the Apple Event handler for the URL event.
    /// Called from the launch observer above, once per
    /// process.
    fn install_handler() {
        let handler = UrlHandler::new();
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: the handler is an instance of the class above,
        // which implements exactly the selector registered here;
        // the two codes are the documented kInternetEventClass
        // and kAEGetURL values. The handler is leaked below, so
        // the registration target outlives every event the
        // manager can dispatch for the rest of the process.
        unsafe {
            manager.setEventHandler_andSelector_forEventClass_andEventID(
                &handler,
                sel!(handleGetURLEvent:withReplyEvent:),
                INTERNET_EVENT_CLASS,
                AE_GET_URL,
            );
        }
        std::mem::forget(handler);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queue is process-shared state, so the tests that
    /// push into it run one at a time: a push from a parallel
    /// test landing between another test's pushes and its drain
    /// would read as a delivery failure that never happened.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// The queue hands each URL out exactly once, in arrival
    /// order, and installs as a harmless no-op on platforms
    /// that never receive an Apple Event.
    #[test]
    fn queued_urls_drain_once_in_order() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = take_urls();
        install_url_handler();
        push_url("whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned());
        push_url("whatshaven://join/AbC123xYz9876543210qWe".to_owned());
        assert_eq!(
            take_urls(),
            [
                "whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned(),
                "whatshaven://join/AbC123xYz9876543210qWe".to_owned(),
            ]
        );
        assert!(take_urls().is_empty(), "delivery is at-most-once");
    }

    /// The event codes are the four-character codes the system
    /// dispatches on; a typo here would register a handler for
    /// an event that never arrives and fail silently.
    #[cfg(target_os = "macos")]
    #[test]
    fn event_codes_are_the_gurl_codes() {
        assert_eq!(macos::INTERNET_EVENT_CLASS, 0x4755_524c);
        assert_eq!(macos::AE_GET_URL, 0x4755_524c);
        assert_eq!(macos::KEY_DIRECT_OBJECT, 0x2d2d_2d2d);
    }

    /// The observed launch notification is AppKit's published
    /// one: a misspelled name would register an observer that
    /// never fires, and the handler would silently never be
    /// installed.
    #[cfg(target_os = "macos")]
    #[test]
    fn launch_notification_is_appkits_published_name() {
        // SAFETY: the constant is AppKit's published
        // notification name, an immutable string constant that
        // is valid for the life of the process; reading it only
        // compares its value, which is what the production
        // observer setup does with the same static.
        let published = unsafe { objc2_app_kit::NSApplicationWillFinishLaunchingNotification };
        assert_eq!(
            published,
            &*objc2_foundation::NSString::from_str("NSApplicationWillFinishLaunchingNotification")
        );
    }

    /// Queueing a URL wakes the app: the registered callback
    /// runs once per queued link, so a link that arrives while
    /// the window is hidden requests the repaint that runs the
    /// hidden-window pass. Clearing the callback stops the wake
    /// without touching the queue itself.
    #[test]
    fn queued_url_wakes_the_app() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = take_urls();
        set_repaint_callback(None);
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = woken.clone();
        set_repaint_callback(Some(std::sync::Arc::new(move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        })));
        push_url("whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned());
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst), "queueing a URL wakes the app");
        assert_eq!(take_urls().len(), 1, "the wake does not consume the queue");
        set_repaint_callback(None);
        woken.store(false, std::sync::atomic::Ordering::SeqCst);
        push_url("whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned());
        assert!(
            !woken.load(std::sync::atomic::Ordering::SeqCst),
            "a cleared callback is never called"
        );
        assert_eq!(take_urls().len(), 1, "the queue still holds the link");
        let _ = take_urls();
    }
}
