//! WKWebView 的文档导航、焦点与冻结帧。
use super::super::hooks::{classify_load_error, LoadFailure};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{define_class, msg_send, DeclaredClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSImageCompressionFactor, NSView, NSWindow,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSURLErrorFailingURLErrorKey, NSURL};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use tauri_runtime_wry::wry::{self, WebViewExtMacOS};

fn mtm() -> Result<MainThreadMarker, String> {
    MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_string())
}
pub fn snapshot_jpeg(
    webview: &wry::WebView,
    quality: f64,
    callback: impl Fn(Result<(Vec<u8>, u32, u32), String>) + Send + 'static,
) -> Result<(), String> {
    let mtm = mtm()?;
    let wk = webview.webview();
    let block = RcBlock::<dyn Fn(*mut NSImage, *mut NSError)>::new(
        move |image: *mut NSImage, error: *mut NSError| {
            // SAFETY: WebKit passes valid or null pointers; we only read.
            let outcome = unsafe {
                if !error.is_null() {
                    Err((*error).localizedDescription().to_string())
                } else if image.is_null() {
                    Err("snapshot returned no image".to_string())
                } else {
                    encode_jpeg(&*image, quality, mtm)
                }
            };
            callback(outcome);
        },
    );
    // SAFETY: main thread, live webview.
    unsafe {
        let config = WKSnapshotConfiguration::new(mtm);
        config.setAfterScreenUpdates(false);
        wk.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
    }
    Ok(())
}

/// # Safety
/// Main thread, live image.
unsafe fn encode_jpeg(
    image: &NSImage,
    quality: f64,
    mtm: MainThreadMarker,
) -> Result<(Vec<u8>, u32, u32), String> {
    let cg = image
        .CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
        .ok_or_else(|| "snapshot has no bitmap".to_string())?;
    let rep = NSBitmapImageRep::initWithCGImage(mtm.alloc(), &cg);
    let width = u32::try_from(rep.pixelsWide()).unwrap_or(0);
    let height = u32::try_from(rep.pixelsHigh()).unwrap_or(0);
    let factor = NSNumber::new_f64(quality);
    let factor_object: &AnyObject = &factor;
    let properties = NSDictionary::from_slices(&[NSImageCompressionFactor], &[factor_object]);
    let data = rep
        .representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
        .ok_or_else(|| "jpeg encoding failed".to_string())?;
    Ok((data.to_vec(), width, height))
}

/// `WKWebView.URL`, or `None` before any navigation has committed (and after
/// a first navigation failed). wry's own `url()` unwraps this and panics.
pub fn current_url(webview: &wry::WebView) -> Option<String> {
    let wk = WebViewExtMacOS::webview(webview);
    // SAFETY: main thread; WebKit hands back an owned NSURL / NSString.
    unsafe {
        wk.URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
    }
}

/// `WKWebView.isLoading`. wry has no navigation-failure callback, so this is
/// the only way to notice that a load ended without finishing.
pub fn is_loading(webview: &wry::WebView) -> bool {
    let wk = WebViewExtMacOS::webview(webview);
    // SAFETY: main thread.
    unsafe { wk.isLoading() }
}

pub fn webview_pointer(webview: &wry::WebView) -> usize {
    Retained::as_ptr(&webview.webview()) as usize
}

/// `window`'s first responder and every view it sits in, innermost first, as
/// pointers comparable with [`webview_pointer`]. Empty when no view holds
/// keyboard focus (the window itself is the first responder).
pub fn first_responder_chain(window: &NSWindow) -> Vec<usize> {
    let mut chain = Vec::new();
    let Some(Ok(mut view)) = window.firstResponder().map(|r| r.downcast::<NSView>()) else {
        return chain;
    };
    loop {
        chain.push(Retained::as_ptr(&view) as usize);
        // SAFETY: main thread (the caller holds the key window), live view.
        match unsafe { view.superview() } {
            Some(parent) => view = parent,
            None => return chain,
        }
    }
}

pub use super::{NavigationEvent, NavigationSink};

thread_local! {
    /// Wrappers by `WKWebView` pointer, kept alive here (`navigationDelegate`
    /// is a weak property).
    static NAV_DELEGATES: RefCell<HashMap<usize, Retained<CodegNavigationDelegate>>> =
        RefCell::new(HashMap::new());
    /// Whether the navigation action currently being decided targets the main
    /// frame. Set around the forward to wry, whose synchronous call into the
    /// navigation handler is the only place the host learns about the action
    /// — and wry's handler signature carries the URL alone.
    static CURRENT_ACTION_MAIN_FRAME: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Inside a navigation handler: does the action being decided target the
/// main frame? `None` outside a decision (other platforms, or a call from
/// elsewhere), which callers treat as "main frame" — the strict reading.
pub fn current_navigation_is_main_frame() -> Option<bool> {
    CURRENT_ACTION_MAIN_FRAME.with(|flag| flag.get())
}

pub struct NavigationDelegateIvars {
    inner: Retained<ProtocolObject<dyn WKNavigationDelegate>>,
    sink: NavigationSink,
    /// The `WKNavigation` that started most recently (by identity). A
    /// redirect, interruption or failure reported for an OLDER navigation
    /// — a superseded load, a download the previous document started — is
    /// not news about the load in flight and is dropped.
    current: Cell<usize>,
}

fn navigation_id(navigation: Option<&WKNavigation>) -> usize {
    navigation.map_or(0, |n| n as *const WKNavigation as usize)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = NavigationDelegateIvars]
    pub struct CodegNavigationDelegate;

    unsafe impl NSObjectProtocol for CodegNavigationDelegate {}

    impl CodegNavigationDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds_to_selector(&self, selector: Sel) -> bool {
            self.class().responds_to(selector) || self.ivars().inner.respondsToSelector(selector)
        }

        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target_for_selector(&self, _selector: Sel) -> *mut AnyObject {
            Retained::as_ptr(&self.ivars().inner) as *mut AnyObject
        }
    }

    unsafe impl WKNavigationDelegate for CodegNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            webview: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: WebKit hands us live objects on the main thread.
            let main_frame = unsafe { action.targetFrame().map(|frame| frame.isMainFrame()) };
            // No target frame = a new window; the strict reading applies.
            CURRENT_ACTION_MAIN_FRAME.with(|flag| flag.set(Some(main_frame.unwrap_or(true))));
            // SAFETY: forwarding the exact delegate arguments on the main thread.
            unsafe {
                let _: () = msg_send![
                    &*self.ivars().inner,
                    webView: webview,
                    decidePolicyForNavigationAction: action,
                    decisionHandler: handler
                ];
            }
            CURRENT_ACTION_MAIN_FRAME.with(|flag| flag.set(None));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start_provisional(&self, webview: &WKWebView, navigation: Option<&WKNavigation>) {
            self.ivars().current.set(navigation_id(navigation));
            // `URL` is the active URL: the provisional one while a load is in
            // flight, so this is where the navigation is heading.
            // SAFETY: main thread, live webview.
            let url = unsafe { webview.URL().and_then(|u| u.absoluteString()) }.map(|s| s.to_string());
            tracing::debug!("[browser] navigation started: {url:?}");
            if let Some(url) = url {
                (self.ivars().sink)(NavigationEvent::Started(url));
            }
        }

        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn did_redirect_provisional(&self, webview: &WKWebView, navigation: Option<&WKNavigation>) {
            if self.is_stale(navigation) {
                return;
            }
            // SAFETY: main thread, live webview; `URL` is the redirect target
            // by the time WebKit reports the redirect.
            let url = unsafe { webview.URL().and_then(|u| u.absoluteString()) }.map(|s| s.to_string());
            tracing::debug!("[browser] navigation redirected: {url:?}");
            if let Some(url) = url {
                (self.ivars().sink)(NavigationEvent::Redirected(url));
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, _webview: &WKWebView, navigation: Option<&WKNavigation>, error: &NSError) {
            if self.is_stale(navigation) {
                tracing::debug!("[browser] ignoring the failure of a superseded navigation");
                return;
            }
            let settles = self.names_current(navigation);
            self.report_failure(error, true, settles);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _webview: &WKWebView, navigation: Option<&WKNavigation>, error: &NSError) {
            if self.is_stale(navigation) {
                return;
            }
            // Not provisional: a page committed and then failed. Nothing
            // below settles on this path, so attribution buys nothing.
            self.report_failure(error, false, false);
        }
    }
);

impl CodegNavigationDelegate {
    fn new(
        inner: Retained<ProtocolObject<dyn WKNavigationDelegate>>,
        sink: NavigationSink,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(NavigationDelegateIvars {
            inner,
            sink,
            current: Cell::new(0),
        });
        // SAFETY: plain NSObject init.
        unsafe { msg_send![super(this), init] }
    }

    /// A callback about a navigation other than the one that started last.
    /// WebKit hands the same `WKNavigation` object to every callback of one
    /// navigation, so identity is the comparison; a callback without one
    /// (nil, as for some engine-internal loads) is taken at face value.
    fn is_stale(&self, navigation: Option<&WKNavigation>) -> bool {
        navigation.is_some_and(|n| n as *const WKNavigation as usize != self.ivars().current.get())
    }

    /// Whether the callback NAMES the navigation that started last — the one
    /// the tab believes is in flight. Stronger than `!is_stale`, which lets a
    /// nil `WKNavigation` through so that a real failure is still reported:
    /// nil names nothing, and a callback that names nothing cannot be used to
    /// SETTLE a navigation. Settling the wrong one takes a live load's address
    /// off the toolbar and retires its watcher, and the load it was really
    /// about is then the only thing left to notice.
    fn names_current(&self, navigation: Option<&WKNavigation>) -> bool {
        navigation.is_some_and(|n| n as *const WKNavigation as usize == self.ivars().current.get())
    }

    fn report_failure(&self, error: &NSError, provisional: bool, settles: bool) {
        let domain = error.domain().to_string();
        let code = i64::try_from(error.code()).unwrap_or(i64::MAX);
        let kind = classify_load_error(&domain, code);
        tracing::debug!(
            "[browser] navigation failed (provisional: {provisional}): {domain} {code} -> {kind:?}: {}",
            error.localizedDescription()
        );
        let Some(kind) = kind else {
            // Not a failure of the page, and the load in flight is over all
            // the same: our own navigation handler cancelled it (a refused
            // redirect target), it turned into a download
            // (WebKitErrorFrameLoadInterruptedByPolicyChange), or it was
            // cancelled outright (`NSURLErrorCancelled`) — a page that
            // navigated itself again mid-flight, a load the user stopped.
            //
            // Said out loud rather than left to the load watcher: nothing
            // else will report this navigation, and a tab left believing one
            // is in flight both spins for ever and, once the watcher gives
            // up on it, puts an error page over a document that is fine.
            //
            // Only for a callback that names the load in flight, though
            // (`settles`). This event SETTLES: it takes the tab's
            // `provisional_url` and bumps `load_seq`, which retires the
            // watcher. A superseded navigation never reaches here
            // (`is_stale`), but one WITHOUT a `WKNavigation` would, and it
            // would settle whatever happens to be in flight instead of
            // itself. Letting the watcher conclude that load a moment later
            // is the cheaper mistake: it settles a tab that has a page and
            // errors one that has none, which is where this would land
            // anyway.
            if provisional && settles {
                (self.ivars().sink)(NavigationEvent::Interrupted);
            } else if provisional {
                tracing::debug!(
                    "[browser] a load ended without naming itself; left to the load watcher"
                );
            }
            return;
        };
        // SAFETY: main thread; the dictionary and its values are live.
        let url = unsafe {
            error
                .userInfo()
                .objectForKey(NSURLErrorFailingURLErrorKey)
                .and_then(|value| value.downcast::<NSURL>().ok())
                .and_then(|url| url.absoluteString())
                .map(|s| s.to_string())
        };
        (self.ivars().sink)(NavigationEvent::Failed(LoadFailure {
            kind,
            message: error.localizedDescription().to_string(),
            url,
            provisional,
        }));
    }
}
/// Wrap the webview's navigation delegate. Idempotent per webview.
pub fn install_navigation_delegate(
    webview: &wry::WebView,
    sink: NavigationSink,
) -> Result<(), String> {
    let mtm = mtm()?;
    let wk = webview.webview();
    let key = Retained::as_ptr(&wk) as usize;
    let installed = NAV_DELEGATES.with(|map| map.borrow().contains_key(&key));
    if installed {
        return Ok(());
    }
    // SAFETY: main thread, live webview.
    let inner = unsafe { wk.navigationDelegate() }
        .ok_or_else(|| "the webview has no navigation delegate to wrap".to_string())?;
    let delegate = CodegNavigationDelegate::new(inner, sink, mtm);
    // SAFETY: main thread; the wrapper is retained in `NAV_DELEGATES` below,
    // which is what keeps the weak `navigationDelegate` valid.
    unsafe { wk.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    NAV_DELEGATES.with(|map| map.borrow_mut().insert(key, delegate));
    Ok(())
}

/// Drop the wrapper of a webview that is going away (call before the wry
/// `WebView` is dropped, on the main thread).
pub fn forget_navigation_delegate(webview: &wry::WebView) {
    let key = webview_pointer(webview);
    NAV_DELEGATES.with(|map| map.borrow_mut().remove(&key));
}

/// A configuration for a document guest: a data store that lives in memory
/// and dies with the webview, so nothing a document stores outlives it or is
/// shared with browser tabs or the app. Nothing here depends on the macOS
/// version — non-persistent stores predate identifier-based ones.
pub fn document_configuration(mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    // SAFETY: main thread; both objects are live.
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        configuration
    }
}
