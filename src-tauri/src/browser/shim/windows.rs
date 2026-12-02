//! WebView2 的文档导航、冻结帧与父窗口尺寸同步。
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tauri::WebviewWindow;
use tauri_runtime_wry::wry::{self, WebViewExtWindows};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Frame, ICoreWebView2Frame2,
    ICoreWebView2Frame7, ICoreWebView2PermissionRequestedEventArgs3, ICoreWebView2_4,
    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PERMISSION_KIND,
    COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_WEB_ERROR_STATUS,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED,
    COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS,
    COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED,
    COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
};
use webview2_com::{
    take_pwstr, CapturePreviewCompletedHandler, FrameChildFrameCreatedEventHandler,
    FrameCreatedEventHandler, FrameNavigationStartingEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, PermissionRequestedEventHandler,
};
use windows::core::{Interface, BOOL, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SHCreateMemStream, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, SetWindowPos, SIZE_MINIMIZED, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER,
    WM_ENTERSIZEMOVE, WM_MOVE, WM_MOVING, WM_NCDESTROY, WM_SETFOCUS, WM_SIZE,
};

use super::super::hooks::LoadFailure;
use super::super::types::BrowserErrorKind;
use super::{NavigationEvent, NavigationSink};

type FrameNavigationSink = std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Default)]
struct SurfaceState {
    loading: Cell<bool>,
    started_url: RefCell<Option<String>>,
    navigation_id: Cell<Option<u64>>,
    navigation: RefCell<Option<NavigationSink>>,
}

thread_local! {
    /// State by `ICoreWebView2` pointer. Main thread only.
    static STATES: RefCell<HashMap<usize, Rc<SurfaceState>>> = RefCell::new(HashMap::new());
}

/// The state of a webview, cloned out so no borrow of the map is held while a
/// sink runs — a sink reaches the registry, which reaches back in here.
fn state(key: usize) -> Option<Rc<SurfaceState>> {
    STATES.with(|states| states.borrow().get(&key).cloned())
}

fn state_of(key: usize) -> Rc<SurfaceState> {
    STATES.with(|states| states.borrow_mut().entry(key).or_default().clone())
}

fn core(webview: &wry::WebView) -> ICoreWebView2 {
    WebViewExtWindows::webview(webview)
}

pub fn webview_pointer(webview: &wry::WebView) -> usize {
    core(webview).as_raw() as usize
}

fn pwstr_out(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut value = PWSTR::null();
    read(&mut value).ok()?;
    Some(take_pwstr(value))
}

// ---------------------------------------------------------------------------
// History, stop, load state
// ---------------------------------------------------------------------------

pub fn is_loading(webview: &wry::WebView) -> bool {
    state(webview_pointer(webview)).is_some_and(|s| s.loading.get())
}

/// The committed URL, or `None` before anything has committed.
pub fn current_url(webview: &wry::WebView) -> Option<String> {
    // SAFETY: main thread, live webview; WebView2 hands back an owned string.
    pwstr_out(|out| unsafe { core(webview).Source(out) }).filter(|u| !u.is_empty())
}

/// Viewport snapshot as JPEG: `(bytes, pixel width, pixel height)`, for the
/// freeze frame a placeholder shows while its surface is hidden.
/// `CapturePreview` has no quality knob — WebView2 picks one — so `quality` is
/// only what the caller would have asked for.
pub fn snapshot_jpeg(
    webview: &wry::WebView,
    quality: f64,
    callback: impl Fn(Result<(Vec<u8>, u32, u32), String>) + Send + 'static,
) -> Result<(), String> {
    let _ = quality;
    // The size the engine will capture, read now: by the time the bytes come
    // back the callback has no webview to ask.
    let fallback = viewport_size(webview);
    capture(
        webview,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
        move |result| {
            callback(result.and_then(|bytes| {
                let (width, height) = jpeg_size(&bytes)
                    .or(fallback)
                    .ok_or_else(|| "snapshot has no readable size".to_string())?;
                Ok((bytes, width, height))
            }))
        },
    )
}

fn viewport_size(webview: &wry::WebView) -> Option<(u32, u32)> {
    let mut bounds = RECT::default();
    // SAFETY: main thread, live controller; a valid out parameter.
    unsafe { WebViewExtWindows::controller(webview).Bounds(&mut bounds) }.ok()?;
    let width = u32::try_from(bounds.right - bounds.left).ok()?;
    let height = u32::try_from(bounds.bottom - bounds.top).ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn capture(
    webview: &wry::WebView,
    format: COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT,
    done: impl FnOnce(Result<Vec<u8>, String>) + 'static,
) -> Result<(), String> {
    let webview2 = core(webview);
    // SAFETY: shlwapi's growable in-memory stream; `None` starts it empty.
    let stream = unsafe { SHCreateMemStream(None) }
        .ok_or_else(|| "cannot allocate a snapshot buffer".to_string())?;
    let filled = stream.clone();
    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        let outcome = match result {
            Ok(()) => read_stream(&filled),
            Err(err) => Err(err.to_string()),
        };
        done(outcome);
        Ok(())
    }));
    // SAFETY: main thread, live webview; WebView2 owns both the stream and the
    // handler until it has called back.
    unsafe { webview2.CapturePreview(format, &stream, &handler) }.map_err(|e| e.to_string())
}

fn read_stream(stream: &IStream) -> Result<Vec<u8>, String> {
    // SAFETY: a live stream this process created; every buffer below is valid
    // for the length passed with it.
    unsafe {
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            stream
                .Read(
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    Some(&mut read),
                )
                .ok()
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buffer[..read as usize]);
        }
    }
}

/// Pixel size of a JPEG, from its frame header. `CapturePreview` reports no
/// dimensions and the placeholder needs the aspect ratio; the controller's
/// bounds are the fallback.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2usize;
    while at + 3 < bytes.len() {
        // Fill bytes between segments.
        if bytes[at] != 0xFF || bytes[at + 1] == 0xFF {
            at += 1;
            continue;
        }
        let marker = bytes[at + 1];
        // Standalone markers: no length follows.
        if marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            at += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        // SOF0…SOF15 carry the size; DHT, JPG and DAC share the range.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((u32::from(width), u32::from(height)));
        }
        at = at.checked_add(2 + length.max(2))?;
    }
    None
}

/// Install the navigation hooks. `navigation` receives what wry does not
/// report; `frames` decides subframe navigations. Idempotent per webview.
pub fn install_navigation_hooks(
    webview: &wry::WebView,
    navigation: NavigationSink,
    frames: FrameNavigationSink,
) -> Result<(), String> {
    let webview2 = core(webview);
    let key = webview2.as_raw() as usize;
    let state = state_of(key);
    if state.navigation.borrow().is_some() {
        return Ok(());
    }
    *state.navigation.borrow_mut() = Some(navigation);
    let mut token = 0i64;
    // SAFETY: main thread, live webview; the handler is owned by it.
    unsafe {
        webview2.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    on_navigation_starting(key, &args);
                }
                Ok(())
            })),
            &mut token,
        )
    }
    .map_err(|e| format!("cannot watch navigation starts: {e}"))?;
    let completed = webview2.clone();
    // SAFETY: main thread, live webview; the handler is owned by it.
    unsafe {
        webview2.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    on_navigation_completed(&completed, key, &args);
                }
                Ok(())
            })),
            &mut token,
        )
    }
    .map_err(|e| format!("cannot watch navigation completions: {e}"))?;
    // 拒绝多文件下载并阻止 WebView2 在客体上显示权限提示。
    unsafe {
        webview2.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    args.PermissionKind(&mut kind)?;
                    if kind == COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS {
                        if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()
                        {
                            let _ = args3.SetSavesInProfile(false);
                        }
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )
    }
    .map_err(|e| format!("cannot deny document downloads: {e}"))?;
    // Subframes: only reachable through the frame objects, and only for frames
    // created after this subscription — which is why it goes in before the
    // first navigation.
    // SAFETY: main thread, live webview; the handler is owned by it.
    let webview4 = webview2
        .cast::<ICoreWebView2_4>()
        .map_err(|e| e.to_string())?;
    unsafe {
        webview4.add_FrameCreated(
            &FrameCreatedEventHandler::create(Box::new(move |_, args| {
                if let Some(frame) = args.and_then(|args| args.Frame().ok()) {
                    watch_frame(&frame, frames.clone());
                }
                Ok(())
            })),
            &mut token,
        )
    }
    .map_err(|e| format!("cannot watch document frames: {e}"))?;
    Ok(())
}

/// Drop the state of a webview that is going away (call before the wry
/// `WebView` is dropped, on the main thread).
pub fn forget_navigation_delegate(webview: &wry::WebView) {
    let key = webview_pointer(webview);
    STATES.with(|states| states.borrow_mut().remove(&key));
}

fn watch_frame(frame: &ICoreWebView2Frame, decide: FrameNavigationSink) {
    let mut token = 0i64;
    let asked = decide.clone();
    // SAFETY: main thread; WebView2 keeps the frame object alive for as long
    // as the frame exists, and with it the handler.
    if let Ok(frame2) = frame.cast::<ICoreWebView2Frame2>() {
        let _ = unsafe {
            frame2.add_NavigationStarting(
                &FrameNavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let uri = pwstr_out(|out| args.Uri(out)).unwrap_or_default();
                    if !asked(&uri) {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )
        };
    }
    // A frame inside the frame is not reported by the webview's own
    // `FrameCreated`; without this an embedded page could nest its way past
    // the rules.
    // SAFETY: main thread, as above.
    if let Ok(frame7) = frame.cast::<ICoreWebView2Frame7>() {
        let _ = unsafe {
            frame7.add_FrameCreated(
                &FrameChildFrameCreatedEventHandler::create(Box::new(move |_, args| {
                    if let Some(child) = args.and_then(|args| args.Frame().ok()) {
                        watch_frame(&child, decide.clone());
                    }
                    Ok(())
                })),
                &mut token,
            )
        };
    }
}

fn report(key: usize, event: NavigationEvent) {
    let sink = state(key).and_then(|s| s.navigation.borrow().clone());
    if let Some(sink) = sink {
        sink(event);
    }
}

fn on_navigation_starting(
    key: usize,
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NavigationStartingEventArgs,
) {
    let mut cancelled = BOOL::from(false);
    let mut redirected = BOOL::from(false);
    // SAFETY: main thread; the args are live and both are valid out parameters.
    unsafe {
        let _ = args.Cancel(&mut cancelled);
        let _ = args.IsRedirected(&mut redirected);
    }
    // wry's own handler ran first and put the host's answer on the args. A
    // refused redirect ends the load in flight; a refused new navigation never
    // started one.
    if cancelled.as_bool() {
        if redirected.as_bool() {
            report(key, NavigationEvent::Interrupted);
        }
        return;
    }
    // SAFETY: main thread; the args are live.
    let Some(uri) = pwstr_out(|out| unsafe { args.Uri(out) }) else {
        return;
    };
    let mut navigation_id = 0u64;
    // SAFETY: main thread; the args are live and this is a valid out parameter.
    unsafe {
        let _ = args.NavigationId(&mut navigation_id);
    }
    if let Some(state) = state(key) {
        state.navigation_id.set(Some(navigation_id));
        state.loading.set(true);
        *state.started_url.borrow_mut() = Some(uri.clone());
    }
    report(
        key,
        if redirected.as_bool() {
            NavigationEvent::Redirected(uri)
        } else {
            NavigationEvent::Started(uri)
        },
    );
}

fn on_navigation_completed(
    webview: &ICoreWebView2,
    key: usize,
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NavigationCompletedEventArgs,
) {
    let mut succeeded = BOOL::from(false);
    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
    let mut navigation_id = 0u64;
    // SAFETY: main thread; the args are live and all three are valid out
    // parameters.
    unsafe {
        let _ = args.IsSuccess(&mut succeeded);
        let _ = args.WebErrorStatus(&mut status);
        let _ = args.NavigationId(&mut navigation_id);
    }
    let Some(state) = state(key) else {
        return;
    };
    if state
        .navigation_id
        .get()
        .is_some_and(|id| id != navigation_id)
    {
        tracing::debug!("[browser] navigation {navigation_id} was superseded ({status:?})");
        return;
    }
    state.navigation_id.set(None);
    state.loading.set(false);
    let url = state.started_url.borrow_mut().take();
    if succeeded.as_bool() {
        return;
    }
    // Did anything commit for the navigation that failed? Chromium puts its
    // own error page in place of a load that failed on its own, so the address
    // that failed is the one showing. A navigation that was ABANDONED —
    // because it turned into a download, or the page started another one —
    // commits nothing and leaves the tab on the document it had. Only the
    // first is a failure of the page: an error page over a perfectly good
    // document the user is still reading is worse than saying nothing. (The
    // engine's status cannot tell them apart: it says the connection was
    // aborted for both.)
    // SAFETY: main thread, live webview.
    let showing = pwstr_out(|out| unsafe { webview.Source(out) });
    if url.is_some() && url != showing {
        tracing::debug!("[browser] navigation abandoned before it committed ({status:?})");
        return;
    }
    let Some(kind) = classify_web_error(status) else {
        // Superseded, stopped by the user, or refused by the host's own
        // handler: not a failure of the page.
        tracing::debug!("[browser] navigation ended without a page ({status:?})");
        return;
    };
    tracing::debug!("[browser] navigation failed: {status:?} -> {kind:?}");
    report(
        key,
        NavigationEvent::Failed(LoadFailure {
            kind,
            // WebView2 has no message for a status, and the status layer words
            // the error itself, in the user's language.
            message: String::new(),
            url,
            provisional: true,
        }),
    );
}

/// Classify a WebView2 navigation failure. `None` means "not a failure of the
/// page" — the cancelled status covers a superseded load, a stop, a navigation
/// our own handler refused, and a response that became a download. The kinds
/// are the same ones macOS derives from `NSURLErrorDomain`.
fn classify_web_error(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<BrowserErrorKind> {
    const TLS: [COREWEBVIEW2_WEB_ERROR_STATUS; 5] = [
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED,
        COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS,
    ];
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
        return None;
    }
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED {
        return Some(BrowserErrorKind::Dns);
    }
    if TLS.contains(&status) {
        return Some(BrowserErrorKind::Tls);
    }
    Some(BrowserErrorKind::Failed)
}

/// Subclass id of the hook below. A subclass is named by (procedure, id) and
/// the procedure is this file's alone, so the number only has to stay put.
const RESIZE_HOOK_ID: usize = 0xC0DE;

/// Give `window` a resize hook of its own — one wry cannot take away.
///
/// A window's own webview is kept fitted to the window by a subclass wry puts
/// on the window: `WM_SIZE` → `ICoreWebView2Controller::SetBounds`, plus the
/// focus and position notices the engine has no other way to hear about. wry
/// installs it for the webview that IS the window's content and for no other
/// — but it removes it whenever ANY webview whose parent is that window is
/// dropped, child webviews included: `impl Drop for InnerWebView` detaches
/// unconditionally (wry 0.55.1 through 0.57.0, `src/webview2/mod.rs:76` in
/// the latter).
///
/// A browser tab IS a child webview of the workspace window, so closing one
/// left that window with no resize hook at all. The app's own webview then
/// kept the size it happened to have at that moment: close a tab while the
/// window is maximised, restore the window, and the app is still drawn at the
/// maximised size — its title bar, and with it the window controls, past the
/// right edge of the window.
///
/// So the window gets a second hook, ours, under an id wry's detach cannot
/// name, doing the same work on the same controller. It goes on before the
/// first tab is built, so the window is never left without one; while wry's is
/// also there both run and set the same bounds twice, which costs a pair of
/// no-ops per resize and nothing else.
///
/// Main thread (the controller is handed out on no other), and idempotent: one
/// hook per window, however many tabs it goes on to host.
pub fn hold_resize_hook(window: &WebviewWindow) -> Result<(), String> {
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let label = window.label().to_string();
    window
        .with_webview(move |platform| {
            let hwnd = HWND(hwnd as _);
            // SAFETY: main thread, and `hwnd` is this window's, alive for as
            // long as the window it belongs to.
            if unsafe { GetWindowSubclass(hwnd, Some(resize_hook_proc), RESIZE_HOOK_ID, None) }
                .as_bool()
            {
                return;
            }
            // The hook's own reference to the controller, held by the window
            // itself from here on and let go of when the window is destroyed.
            let held = Box::into_raw(Box::new(platform.controller()));
            // SAFETY: as above; `held` is a live, leaked `Box` for exactly as
            // long as the subclass that carries it.
            let installed = unsafe {
                SetWindowSubclass(hwnd, Some(resize_hook_proc), RESIZE_HOOK_ID, held as usize)
            };
            if !installed.as_bool() {
                // Nothing carries the reference now.
                drop(unsafe { Box::from_raw(held) });
                tracing::warn!(
                    "[browser] window {label}: no resize hook of its own; closing a tab will \
                     leave the app's webview at the size it had"
                );
            }
        })
        .map_err(|e| e.to_string())
}

/// What wry's own parent subclass does, for a window that may lose it. The
/// reference data is the window's `ICoreWebView2Controller`; see
/// [`hold_resize_hook`].
///
/// wry's `PARENT_DESTROY_MESSAGE` is deliberately not among the messages
/// answered here: that message is how wry tells its own hook to let go, and
/// this one outliving it is the whole point.
unsafe extern "system" fn resize_hook_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    held: usize,
) -> LRESULT {
    if held == 0 {
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }
    let controller = held as *const ICoreWebView2Controller;
    match msg {
        WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
            let mut client = RECT::default();
            if GetClientRect(hwnd, &mut client).is_ok() {
                let width = client.right - client.left;
                let height = client.bottom - client.top;
                let _ = (*controller).SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                });
                // `SetBounds` sizes what the engine draws; this sizes the
                // window it draws into, which is wry's and not this window.
                let mut host = HWND::default();
                if (*controller).ParentWindow(&mut host).is_ok() {
                    let _ = SetWindowPos(
                        host,
                        None,
                        0,
                        0,
                        width,
                        height,
                        SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                }
            }
        }
        // The window took the keyboard itself: the page is what should have
        // it. (A tab with focus keeps it — focus is on ITS window then, and
        // this message is for a window that has none of its own.)
        WM_SETFOCUS | WM_ENTERSIZEMOVE => {
            let _ = (*controller).MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
        // Everything the engine places in screen coordinates — a select
        // dropdown, the IME candidates — is placed from where it last heard
        // the window was.
        WM_MOVE | WM_MOVING => {
            let _ = (*controller).NotifyParentWindowPositionChanged();
        }
        // The window is going; the hook goes with it, and the reference it
        // carried is dropped here because nothing else holds this clone.
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(resize_hook_proc), RESIZE_HOOK_ID);
            drop(Box::from_raw(held as *mut ICoreWebView2Controller));
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}
