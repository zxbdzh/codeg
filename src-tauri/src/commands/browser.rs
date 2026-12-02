//! 桌面 HTML 预览的原生文档客体命令。
use crate::app_error::AppCommandError;
use crate::browser::doc_guest::{self, DocGuestState, DocGuests, DocMode};
use crate::browser::registry::{BrowserRegistry, BrowserTab};
use crate::browser::surface::BrowserSurface;
use crate::browser::types::{Bounds, BrowserCapabilities, BrowserTabState, FrozenFrame};
use crate::browser::{events, hooks};
use base64::Engine;
use std::time::Duration;
use tauri::{AppHandle, Manager, State, Url, WebviewWindow};

fn validate_tab_id(tab_id: &str) -> Result<(), AppCommandError> {
    let ok = !tab_id.is_empty()
        && tab_id.len() <= 64
        && tab_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(AppCommandError::invalid_input(format!(
            "invalid browser tab id {tab_id:?}"
        )))
    }
}
fn window_err(what: &str, err: impl std::fmt::Display) -> AppCommandError {
    AppCommandError::window(what.to_string(), err.to_string())
}

pub struct DocOpenParams {
    pub tab_id: String,
    /// Absolute path of the HTML file.
    pub path: String,
    /// Directory to confine the document to (the owning workspace folder);
    /// the file's own directory when absent or not containing the file.
    pub root: Option<String>,
    pub bounds: Bounds,
    pub background: bool,
}

/// What `browser_doc_open` answers: the tab like any other, and the guest's
/// own state (mode, root, URL).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocOpenResult {
    pub state: BrowserTabState,
    pub doc: DocGuestState,
}

#[cfg_attr(
    not(all(
        feature = "browser-child",
        any(target_os = "macos", target_os = "windows")
    )),
    // Everything below the surface is dead where there is no embedded surface:
    // `doc_guest::supported()` is false there, and the block that would build
    // one is a `return`. It still has to compile.
    allow(unreachable_code, unused_variables)
)]
pub fn doc_open_core(
    app: &AppHandle,
    owner: &WebviewWindow,
    registry: &BrowserRegistry,
    guests: &DocGuests,
    params: DocOpenParams,
) -> Result<DocOpenResult, AppCommandError> {
    validate_tab_id(&params.tab_id)?;
    let reservation = registry.reserve(&params.tab_id)?;
    if !doc_guest::supported() {
        return Err(AppCommandError::invalid_input(
            "document guests need the embedded browser surface",
        ));
    }
    let (root, entry) = doc_guest::resolve_document(&params.path, params.root.as_deref())
        .map_err(AppCommandError::invalid_input)?;
    let grant = guests
        .grant_for(root, entry)
        .map_err(AppCommandError::invalid_input)?;
    let url = grant.document_url();
    let parsed = Url::parse(&url)
        .map_err(|e| AppCommandError::invalid_input(format!("bad document url {url:?}: {e}")))?;
    let label = doc_guest::doc_label(&params.tab_id);
    // Annotated because on a platform without the embedded surface the block
    // below is nothing but a `return`, and a diverging block tells the
    // compiler nothing about what the rest of this function is holding.
    let surface: BrowserSurface = {
        #[cfg(all(
            feature = "browser-child",
            any(target_os = "macos", target_os = "windows")
        ))]
        {
            crate::browser::surface_child::create_document(
                app,
                owner,
                &params.tab_id,
                &label,
                params.bounds,
                params.background,
                grant.clone(),
            )
            .map_err(|e| window_err("Failed to create document webview", e))?
        }
        #[cfg(not(all(
            feature = "browser-child",
            any(target_os = "macos", target_os = "windows")
        )))]
        {
            let _ = (owner, &label, reservation);
            return Err(AppCommandError::invalid_input(
                "document guests need the embedded browser surface",
            ));
        }
    };
    let state = BrowserTabState {
        tab_id: params.tab_id.clone(),
        owner_window: owner.label().to_string(),
        url: String::new(),
        requested_url: url.clone(),
        title: String::new(),
        loading: true,
        error: None,
    };
    if let Err(err) = registry.insert_reserved(
        BrowserTab::new(
            state.clone(),
            surface.clone(),
            params.bounds,
            !params.background,
        ),
        reservation,
    ) {
        let _ = surface.close();
        return Err(err);
    }
    guests.bind(&params.tab_id, grant.clone());
    if let Err(err) = surface.navigate(doc_guest::engine_url(&parsed)) {
        registry.remove(&params.tab_id);
        guests.unbind(&params.tab_id);
        let _ = surface.close();
        return Err(window_err("Failed to load the document", err));
    }
    hooks::begin_load(app, &params.tab_id);
    events::emit_state(app, &state);
    let doc = grant.state(&params.tab_id);
    events::emit_doc_state(app, &doc);
    Ok(DocOpenResult { state, doc })
}

/// The user's choice of mode for a document. Takes effect on the reload
/// this performs: the CSP travels with the document, and a fresh approval
/// starts counting from now.
pub fn doc_set_mode_core(
    app: &AppHandle,
    registry: &BrowserRegistry,
    guests: &DocGuests,
    tab_id: &str,
    mode: DocMode,
) -> Result<DocGuestState, AppCommandError> {
    let grant = guests
        .for_tab(tab_id)
        .ok_or_else(|| AppCommandError::not_found(format!("document guest {tab_id} not found")))?;
    let surface = surface_of(registry, tab_id)?;
    grant.set_mode(mode);
    let doc = grant.state(tab_id);
    events::emit_doc_state(app, &doc);
    reload_document(app, registry, tab_id, &surface, &grant.document_url())?;
    Ok(doc)
}

/// Load a document guest's page again so the policy in force travels with
/// it. Nothing committed yet (the first load still in flight, or refused):
/// navigate to the document instead — a reload has nothing to reload, and
/// the general retry path would refuse a `codeg-doc:` address.
fn reload_document(
    app: &AppHandle,
    registry: &BrowserRegistry,
    tab_id: &str,
    surface: &BrowserSurface,
    document_url: &str,
) -> Result<(), AppCommandError> {
    let state = registry.update_state(tab_id, |state| {
        state.requested_url = document_url.to_string();
        state.loading = true;
        state.error = None;
    });
    if surface.url().is_ok() {
        surface
            .reload()
            .map_err(|e| window_err("Failed to reload the document", e))?;
    } else {
        let url = Url::parse(document_url).map_err(|e| {
            AppCommandError::invalid_input(format!("bad document url {document_url:?}: {e}"))
        })?;
        surface
            .navigate(doc_guest::engine_url(&url))
            .map_err(|e| window_err("Failed to load the document", e))?;
    }
    hooks::begin_load(app, tab_id);
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
    Ok(())
}

pub fn doc_state_core(guests: &DocGuests, tab_id: &str) -> Result<DocGuestState, AppCommandError> {
    guests
        .for_tab(tab_id)
        .map(|grant| grant.state(tab_id))
        .ok_or_else(|| AppCommandError::not_found(format!("document guest {tab_id} not found")))
}

fn surface_of(registry: &BrowserRegistry, tab_id: &str) -> Result<BrowserSurface, AppCommandError> {
    registry
        .surface(tab_id)
        .ok_or_else(|| AppCommandError::not_found(format!("browser tab {tab_id} not found")))
}

fn close_core(app: &AppHandle, registry: &BrowserRegistry, tab_id: &str) {
    if let Some(tab) = registry.remove(tab_id) {
        let _ = tab.surface.close();
        if let Some(guests) = app.try_state::<DocGuests>() {
            guests.unbind(tab_id);
        }
        events::emit_closed(app, tab_id);
    }
}

/// Called from the window-event hook when a window is destroyed: its tabs go
/// with it. Errors are ignored — a child webview of a destroyed window is
/// already gone.
pub fn close_all_for_owner(app: &AppHandle, owner_window: &str) {
    if let Some(registry) = app.try_state::<BrowserRegistry>() {
        for tab in registry.remove_by_owner(owner_window) {
            let _ = tab.surface.close();
            if let Some(guests) = app.try_state::<DocGuests>() {
                guests.unbind(&tab.state.tab_id);
            }
        }
    }
}

fn set_bounds_core(
    registry: &BrowserRegistry,
    tab_id: &str,
    bounds: Bounds,
) -> Result<(), AppCommandError> {
    let surface = surface_of(registry, tab_id)?;
    let visible = registry.update(tab_id, |tab| {
        tab.last_bounds = bounds;
        tab.visible
    });
    // 在主线程读取最新位置，避免分栏拖动中的旧请求覆盖新位置。
    if visible == Some(true) {
        surface
            .sync_geometry()
            .map_err(|e| window_err("Failed to move document webview", e))?;
    }
    Ok(())
}

const FREEZE_JPEG_QUALITY: f64 = 0.8;
/// How long a hide may wait for its freeze frame. Longer than this and the
/// overlay would sit under the page for a visible moment; the hide then goes
/// ahead without a frame.
const FREEZE_CAPTURE_TIMEOUT: Duration = Duration::from_millis(250);

/// The frame the surface shows now, for the placeholder to paint while the
/// surface is hidden. `None` whenever it cannot be had in time — a blank
/// placeholder is the state before this existed, never an error.
async fn capture_freeze_frame(surface: &BrowserSurface) -> Option<FrozenFrame> {
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<(Vec<u8>, u32, u32), String>>();
    let tx = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
    if let Err(err) = surface.snapshot_jpeg(FREEZE_JPEG_QUALITY, move |result| {
        if let Some(tx) = tx.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = tx.send(result);
        }
    }) {
        tracing::debug!("[browser] no freeze frame: {err}");
        return None;
    }
    match tokio::time::timeout(FREEZE_CAPTURE_TIMEOUT, rx).await {
        Ok(Ok(Ok((bytes, width, height)))) => Some(FrozenFrame {
            mime: "image/jpeg".to_string(),
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
            width,
            height,
        }),
        Ok(Ok(Err(err))) => {
            tracing::debug!("[browser] freeze frame failed: {err}");
            None
        }
        Ok(Err(_)) | Err(_) => {
            tracing::debug!("[browser] freeze frame did not arrive in time");
            None
        }
    }
}

/// The frame the surface shows right now, leaving its visibility alone.
///
/// Capturing and hiding in one call (`set_visible_core` below, which still
/// does) means the placeholder has nothing to paint until the answer gets
/// back — a blank gap as wide as an IPC round trip, seen as a flash when a
/// menu opens over a page. Taking the frame first lets the caller paint it
/// UNDER the still-visible native view, where it shows nothing, and hide only
/// once it is on screen: the view goes and the still is already there.
pub async fn freeze_frame_core(
    registry: &BrowserRegistry,
    tab_id: &str,
) -> Result<Option<FrozenFrame>, AppCommandError> {
    let surface = surface_of(registry, tab_id)?;
    // An owned window is not painted into a placeholder, so no still of it
    // would ever be shown. A hidden surface has nothing on screen to capture
    // and answers with a blank or a stale frame on some platforms, which is
    // worse than the caller's own fallback.
    if registry.update(tab_id, |tab| tab.visible) != Some(true) {
        return Ok(None);
    }
    Ok(capture_freeze_frame(&surface).await)
}

/// Show or hide a surface. Hiding with `freeze` first captures the frame the
/// surface shows and hands it back, so the placeholder can keep showing the
/// page while an overlay is open over it; the capture is asynchronous, and a
/// request that a newer one overtook meanwhile is dropped rather than
/// applied late. Kept as the fallback for callers that could not take a frame
/// up front (`freeze_frame_core`) — a late still beats none.
pub async fn set_visible_core(
    owner: &WebviewWindow,
    registry: &BrowserRegistry,
    tab_id: &str,
    visible: bool,
    handoff_focus: bool,
    freeze: bool,
) -> Result<Option<FrozenFrame>, AppCommandError> {
    // The surface and the request's stamp (its sequence number and the
    // tab's incarnation) are taken in ONE registry operation: taken apart, a
    // close-and-reopen of the same id in between would pair the old surface
    // with the new tab's stamp. Then the tab's lock: requests apply one at a
    // time and in the order they came, and one that a newer request has
    // overtaken while it waited or captured is dropped rather than applied
    // late (the newer one carries the state that stands).
    let (surface, stamp) = registry
        .update(tab_id, |tab| {
            tab.visible_seq += 1;
            (tab.surface.clone(), (tab.visible_seq, tab.generation))
        })
        .ok_or_else(|| AppCommandError::not_found(format!("browser tab {tab_id} not found")))?;
    let lock = registry.visibility_lock(tab_id);
    let _applying = lock.lock().await;
    // Both the sequence and the incarnation: the id may have been closed and
    // reopened while this waited, and the new tab's own counter must not be
    // mistaken for ours.
    let current = || registry.update(tab_id, |tab| (tab.visible_seq, tab.generation));
    if current() != Some(stamp) {
        return Ok(None);
    }
    let mut frame = None;
    if !visible && freeze {
        frame = capture_freeze_frame(&surface).await;
    }
    // Check and record in one operation, so nothing can come between the
    // last look at the stamp and the state change it guards.
    let Some(Some(())) = registry.update(tab_id, |tab| {
        if (tab.visible_seq, tab.generation) != stamp {
            return None;
        }
        tab.visible = visible;
        Some(())
    }) else {
        return Ok(None);
    };
    if visible {
        surface
            .sync_geometry()
            .map_err(|e| window_err("Failed to move document webview", e))?;
        surface
            .show()
            .map_err(|e| window_err("Failed to show browser surface", e))?;
    } else {
        // Keyboard focus must not stay inside a hidden native view: the
        // overlay that caused the hide would never receive Esc / Tab.
        if handoff_focus {
            let _ = owner.set_focus();
        }
        surface
            .hide()
            .map_err(|e| window_err("Failed to hide browser surface", e))?;
    }
    Ok(frame)
}

fn reload_core(
    app: &AppHandle,
    registry: &BrowserRegistry,
    tab_id: &str,
) -> Result<(), AppCommandError> {
    let surface = surface_of(registry, tab_id)?;
    let grant = app
        .state::<DocGuests>()
        .for_tab(tab_id)
        .ok_or_else(|| AppCommandError::not_found(format!("document guest {tab_id} not found")))?;
    reload_document(app, registry, tab_id, &surface, &grant.document_url())
}

#[tauri::command]
pub fn browser_capabilities() -> BrowserCapabilities {
    BrowserCapabilities {
        doc_guest: doc_guest::supported(),
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn browser_doc_open(
    app: AppHandle,
    window: WebviewWindow,
    registry: State<'_, BrowserRegistry>,
    guests: State<'_, DocGuests>,
    tab_id: String,
    path: String,
    root: Option<String>,
    bounds: Bounds,
    background: Option<bool>,
) -> Result<DocOpenResult, AppCommandError> {
    doc_open_core(
        &app,
        &window,
        &registry,
        &guests,
        DocOpenParams {
            tab_id,
            path,
            root,
            bounds,
            background: background.unwrap_or(false),
        },
    )
}

#[tauri::command]
pub async fn browser_doc_set_mode(
    app: AppHandle,
    registry: State<'_, BrowserRegistry>,
    guests: State<'_, DocGuests>,
    tab_id: String,
    mode: DocMode,
) -> Result<DocGuestState, AppCommandError> {
    doc_set_mode_core(&app, &registry, &guests, &tab_id, mode)
}

#[tauri::command]
pub async fn browser_doc_state(
    guests: State<'_, DocGuests>,
    tab_id: String,
) -> Result<DocGuestState, AppCommandError> {
    doc_state_core(&guests, &tab_id)
}

#[tauri::command]
pub async fn browser_close(
    app: AppHandle,
    registry: State<'_, BrowserRegistry>,
    tab_id: String,
) -> Result<(), AppCommandError> {
    close_core(&app, &registry, &tab_id);
    Ok(())
}

#[tauri::command]
pub async fn browser_set_bounds(
    registry: State<'_, BrowserRegistry>,
    tab_id: String,
    bounds: Bounds,
) -> Result<(), AppCommandError> {
    set_bounds_core(&registry, &tab_id, bounds)
}

#[tauri::command]
pub async fn browser_set_visible(
    window: WebviewWindow,
    registry: State<'_, BrowserRegistry>,
    tab_id: String,
    visible: bool,
    handoff_focus: Option<bool>,
    freeze: Option<bool>,
) -> Result<Option<FrozenFrame>, AppCommandError> {
    set_visible_core(
        &window,
        &registry,
        &tab_id,
        visible,
        handoff_focus.unwrap_or(false),
        freeze.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn browser_freeze_frame(
    registry: State<'_, BrowserRegistry>,
    tab_id: String,
) -> Result<Option<FrozenFrame>, AppCommandError> {
    freeze_frame_core(&registry, &tab_id).await
}

#[tauri::command]
pub async fn browser_reload(
    app: AppHandle,
    registry: State<'_, BrowserRegistry>,
    tab_id: String,
) -> Result<(), AppCommandError> {
    reload_core(&app, &registry, &tab_id)
}
