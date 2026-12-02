//! 平台原生子 WebView。每个本地 HTML 预览有独立的文档授权。
use super::doc_guest::{self, DocGrant, DocGuests, GuestNavigation};
use super::registry::BrowserRegistry;
#[cfg(target_os = "macos")]
use super::shim::macos as shim;
#[cfg(target_os = "windows")]
use super::shim::windows as shim;
use super::types::{Bounds, NavigationBlockReason};
use super::{events, hooks};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;
use tauri::{AppHandle, Manager, Url, WebviewWindow};
use tauri_runtime_wry::wry::{self, dpi, NewWindowResponse, PageLoadEvent, Rect, WebViewBuilder};

thread_local! {
    static SURFACES: RefCell<HashMap<String, wry::WebView>> = RefCell::new(HashMap::new());
}

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();
/// Must be called once from the main thread (tauri's `setup` hook) before any
/// surface is created; lets `ChildHandle` run inline instead of deadlocking
/// when it is used from a wry callback.
pub fn init_main_thread() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
}

fn on_main_thread() -> bool {
    MAIN_THREAD.get() == Some(&std::thread::current().id())
}

#[derive(Debug, thiserror::Error)]
pub enum ChildError {
    #[error("browser surface {0} is gone")]
    Gone(String),
    #[error("main-thread dispatch failed: {0}")]
    Dispatch(String),
    #[error("{0}")]
    Op(String),
}

fn run_on_main<R: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, ChildError> {
    if on_main_thread() {
        return Ok(f());
    }
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| ChildError::Dispatch(e.to_string()))?;
    rx.recv().map_err(|e| ChildError::Dispatch(e.to_string()))
}

fn rect(bounds: Bounds) -> Rect {
    Rect {
        position: dpi::Position::Logical(dpi::LogicalPosition::new(bounds.x, bounds.y)),
        size: dpi::Size::Logical(dpi::LogicalSize::new(bounds.width, bounds.height)),
    }
}

/// Main thread only: the tab whose surface has keyboard focus in `window` —
/// its webview is the window's first responder, or holds the view that is.
#[cfg(target_os = "macos")]
pub fn tab_with_keyboard_focus(window: &objc2_app_kit::NSWindow) -> Option<String> {
    shim::first_responder_chain(window)
        .into_iter()
        .find_map(|pointer| {
            SURFACES.with(|surfaces| {
                surfaces
                    .borrow()
                    .iter()
                    .find(|(_, webview)| shim::webview_pointer(webview) == pointer)
                    .map(|(id, _)| id.clone())
            })
        })
}

/// Inside a navigation handler: is the action being decided for the main
/// frame? Where the platform cannot say, the strict answer.
fn current_navigation_is_main_frame() -> bool {
    #[cfg(target_os = "macos")]
    {
        shim::current_navigation_is_main_frame().unwrap_or(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Main thread only: forget a tab's webview together with everything hung
/// on it. `true` when there was one.
fn drop_surface(id: &str) -> bool {
    SURFACES.with(|s| {
        let removed = s.borrow_mut().remove(id);
        if let Some(webview) = &removed {
            shim::forget_navigation_delegate(webview);
        }
        removed.is_some()
    })
}
#[derive(Clone, Debug)]
pub struct ChildHandle {
    tab_id: String,
    app: AppHandle,
}

impl ChildHandle {
    /// Run `f` against the live webview on the main thread.
    fn with<R: Send + 'static>(
        &self,
        f: impl FnOnce(&wry::WebView) -> R + Send + 'static,
    ) -> Result<R, ChildError> {
        let id = self.tab_id.clone();
        run_on_main(&self.app, move || {
            SURFACES.with(|s| {
                let surfaces = s.borrow();
                let webview = surfaces.get(&id)?;
                Some(f(webview))
            })
        })?
        .ok_or_else(|| ChildError::Gone(self.tab_id.clone()))
    }

    fn op(
        &self,
        f: impl FnOnce(&wry::WebView) -> wry::Result<()> + Send + 'static,
    ) -> Result<(), ChildError> {
        self.with(move |wv| f(wv).map_err(|e| e.to_string()))?
            .map_err(ChildError::Op)
    }

    pub fn navigate(&self, url: Url) -> Result<(), ChildError> {
        self.op(move |wv| wv.load_url(url.as_str()))
    }

    pub fn reload(&self) -> Result<(), ChildError> {
        self.op(|wv| wv.reload())
    }

    /// The committed URL. `Err` while nothing has committed yet — never
    /// wry's `url()`, whose `unwrap` of a nil `WKWebView.URL` panics the
    /// main thread.
    pub fn url(&self) -> Result<String, ChildError> {
        self.with(shim::current_url)?
            .ok_or_else(|| ChildError::Op("no committed URL yet".into()))
    }

    /// Whether the engine still has a navigation in flight.
    pub fn is_loading(&self) -> Result<bool, ChildError> {
        self.with(shim::is_loading)
    }

    pub fn sync_geometry(&self) -> Result<(), ChildError> {
        let app = self.app.clone();
        let tab_id = self.tab_id.clone();
        self.op(move |webview| {
            // 在 UI 线程上读取最新位置，避免较早的拖动请求覆盖较新的位置。
            if let Some(bounds) = app
                .state::<BrowserRegistry>()
                .update(&tab_id, |tab| tab.last_bounds)
            {
                webview.set_bounds(rect(bounds))?;
            }
            Ok(())
        })
    }

    pub fn show(&self) -> Result<(), ChildError> {
        self.op(|wv| wv.set_visible(true))
    }
    pub fn hide(&self) -> Result<(), ChildError> {
        self.op(|wv| wv.set_visible(false))
    }

    /// The frame as displayed now, JPEG-encoded, for the freeze frame.
    pub fn snapshot_jpeg(
        &self,
        quality: f64,
        callback: impl Fn(Result<(Vec<u8>, u32, u32), String>) + Send + 'static,
    ) -> Result<(), ChildError> {
        self.with(move |wv| shim::snapshot_jpeg(wv, quality, callback))?
            .map_err(ChildError::Op)
    }

    /// Detach and drop the webview (on the main thread; wry removes the
    /// native view from the window when the `WebView` drops).
    pub fn close(&self) -> Result<(), ChildError> {
        let id = self.tab_id.clone();
        let removed = run_on_main(&self.app, move || drop_surface(&id))?;
        if removed {
            Ok(())
        } else {
            Err(ChildError::Gone(self.tab_id.clone()))
        }
    }
}

/// The `codeg-doc:` handler of one document guest. Registered on the guest's
/// builder alone, bound to its grant, and checked against the webview it is
/// called for; the file work happens off the main thread (the engine calls
/// here on it), and a request that ends dynamic mode reports the new state.
fn document_protocol(
    app: &AppHandle,
    tab_id: &str,
    label: &str,
    grant: Arc<DocGrant>,
) -> impl Fn(wry::WebViewId<'_>, wry::http::Request<Vec<u8>>, wry::RequestAsyncResponder) + 'static
{
    let app = app.clone();
    let tab_id = tab_id.to_string();
    let label = label.to_string();
    move |webview_id, request, responder| {
        if webview_id != label {
            tracing::warn!(
                "[browser] document request from webview {webview_id:?} refused (handler belongs to {label})"
            );
            responder.respond(doc_guest::forbidden());
            return;
        }
        let grant = grant.clone();
        let app = app.clone();
        let tab_id = tab_id.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let served = grant.serve(&request);
            let reset = served.reset.is_some();
            if let Some(reset) = &served.reset {
                tracing::info!(
                    "[browser] document {tab_id}: {} {:?} after scripts were enabled; back in safe mode",
                    reset.path,
                    reset.reason
                );
                events::emit_doc_state(&app, &grant.state(&tab_id));
            }
            responder.respond(served.response);
            // The documents that are loading were served under the dynamic
            // policy; reload every guest of this grant so the safe one
            // applies to the whole page everywhere, not only to the file
            // that was refused in this guest. Done here, not left to the
            // frontend, so the fence holds with nobody watching.
            if reset {
                let registry = app.try_state::<BrowserRegistry>();
                let guests = app.try_state::<DocGuests>();
                if let (Some(registry), Some(guests)) = (registry, guests) {
                    for id in guests.tabs_of(&grant) {
                        let Some(surface) = registry.surface(&id) else {
                            continue;
                        };
                        if let Err(err) = surface.reload() {
                            tracing::warn!(
                                "[browser] document {id}: reload after reset failed: {err}"
                            );
                        } else {
                            hooks::begin_load(&app, &id);
                        }
                    }
                }
            }
        });
    }
}

pub fn create_document(
    app: &AppHandle,
    owner: &WebviewWindow,
    tab_id: &str,
    label: &str,
    bounds: Bounds,
    background: bool,
    grant: Arc<DocGrant>,
) -> Result<ChildHandle, ChildError> {
    let handle = ChildHandle {
        tab_id: tab_id.to_owned(),
        app: app.clone(),
    };
    let app = app.clone();
    let owner = owner.clone();
    let id = tab_id.to_owned();
    let label = label.to_owned();
    run_on_main(&app.clone(), move || {
        let webview = build_document(&app, &owner, &id, &label, bounds, !background, grant)?;
        SURFACES.with(|s| s.borrow_mut().insert(id, webview));
        Ok::<(), String>(())
    })?
    .map_err(ChildError::Op)?;
    Ok(handle)
}

fn build_document(
    app: &AppHandle,
    owner: &WebviewWindow,
    tab_id: &str,
    label: &str,
    bounds: Bounds,
    visible: bool,
    grant: Arc<DocGrant>,
) -> Result<wry::WebView, String> {
    let nav_app = app.clone();
    let nav_id = tab_id.to_owned();
    let nav_grant = grant.clone();
    let builder = WebViewBuilder::new()
        .with_id(label)
        .with_bounds(rect(bounds))
        .with_visible(visible)
        .with_focused(false)
        .with_devtools(false)
        .with_hotkeys_zoom(true)
        .with_navigation_handler(move |url| {
            let Ok(parsed) = Url::parse(&url) else {
                return false;
            };
            let main_frame = current_navigation_is_main_frame();
            let reason = match doc_guest::guest_navigation(&parsed, nav_grant.host(), main_frame) {
                GuestNavigation::Allow => return true,
                GuestNavigation::External => NavigationBlockReason::External,
                GuestNavigation::Scheme => NavigationBlockReason::Scheme,
            };
            if main_frame {
                hooks::navigation_blocked(&nav_app, &nav_id, &url, reason);
            }
            false
        })
        .with_on_page_load_handler({
            let app = app.clone();
            let id = tab_id.to_string();
            move |event, url| {
                if let Ok(url) = Url::parse(&url) {
                    hooks::page_load(&app, &id, &url, matches!(event, PageLoadEvent::Started));
                }
            }
        })
        .with_document_title_changed_handler({
            let app = app.clone();
            let id = tab_id.to_string();
            move |title| hooks::title_changed(&app, &id, title)
        })
        // A document does not download and does not open windows: both
        // are refused and reported, and a web address a `window.open`
        // names is offered to the user like a link would be.
        .with_download_started_handler({
            let app = app.clone();
            let id = tab_id.to_string();
            move |url, _destination| {
                hooks::navigation_blocked(&app, &id, &url, NavigationBlockReason::Download);
                false
            }
        })
        .with_new_window_req_handler({
            let app = app.clone();
            let id = tab_id.to_string();
            move |url, _features| {
                let reason = match Url::parse(&url) {
                    Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => {
                        NavigationBlockReason::External
                    }
                    _ => NavigationBlockReason::Scheme,
                };
                hooks::navigation_blocked(&app, &id, &url, reason);
                NewWindowResponse::Deny
            }
        })
        .with_asynchronous_custom_protocol(
            doc_guest::DOC_SCHEME.to_string(),
            document_protocol(app, tab_id, label, grant.clone()),
        );

    #[cfg(target_os = "macos")]
    let builder = {
        use tauri_runtime_wry::wry::WebViewBuilderExtMacos;
        let mtm = objc2::MainThreadMarker::new().ok_or("not on the main thread")?;
        builder.with_webview_configuration(shim::document_configuration(mtm))
    };
    #[cfg(target_os = "windows")]
    let builder = {
        // Wry 会在子 WebView 销毁时移除父窗口自己的尺寸监听。
        if let Err(err) = shim::hold_resize_hook(owner) {
            tracing::warn!("[doc-guest] resize hook unavailable: {err}");
        }
        // 客体之间依靠各自的 origin 隔离，隐私模式保留在独立的数据目录。
        builder.with_incognito(true)
    };
    let webview = builder.build_as_child(owner).map_err(|e| e.to_string())?;
    let navigation = hooks::navigation_sink(app, tab_id);
    #[cfg(target_os = "macos")]
    let installed = shim::install_navigation_delegate(&webview, navigation);
    #[cfg(target_os = "windows")]
    let installed = shim::install_navigation_hooks(
        &webview,
        navigation,
        Arc::new(move |url| {
            Url::parse(url).is_ok_and(|url| {
                matches!(
                    doc_guest::guest_navigation(&url, grant.host(), false),
                    GuestNavigation::Allow
                )
            })
        }),
    );
    // 平台钩子保护所有子框架。无法装配时，不加载用户提供的文档。
    if let Err(err) = installed {
        shim::forget_navigation_delegate(&webview);
        return Err(err);
    }
    Ok(webview)
}
