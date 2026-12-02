//! 原生 WebView 的加载、标题及拒绝导航事件。
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
use super::types::NavigationBlockReason;
use super::types::{BrowserErrorInfo, BrowserErrorKind, BrowserTabState};
use super::{events, registry::BrowserRegistry};
use std::time::Duration;
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
use tauri::Url;
use tauri::{AppHandle, Manager};

#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_sink(app: &AppHandle, tab_id: &str) -> super::shim::NavigationSink {
    use super::shim::NavigationEvent;

    let app = app.clone();
    let tab_id = tab_id.to_string();
    std::sync::Arc::new(move |event| match event {
        NavigationEvent::Started(url) => {
            if let Ok(url) = Url::parse(&url) {
                navigation_started(&app, &tab_id, &url);
            }
        }
        NavigationEvent::Redirected(url) => {
            if let Ok(url) = Url::parse(&url) {
                navigation_redirected(&app, &tab_id, &url);
            }
        }
        NavigationEvent::Interrupted => navigation_interrupted(&app, &tab_id),
        NavigationEvent::Failed(failure) => navigation_failed(&app, &tab_id, failure),
    })
}

/// Where a platform's "the page asked for this window to be closed" callback

#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn page_load(app: &AppHandle, tab_id: &str, url: &Url, started: bool) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    if let Some(state) = registry.update(tab_id, |tab| {
        let failed_address = (started && url.as_str() == "about:blank")
            .then(|| tab.provisional_url.take())
            .flatten()
            .filter(|url| url != "about:blank");
        if started {
            tab.provisional_url = None;
        }
        let state = &mut tab.state;
        state.url = url.to_string();
        state.loading = started && failed_address.is_none();
        if started {
            state.title.clear();
            state.error = failed_address.map(|url| BrowserErrorInfo {
                kind: BrowserErrorKind::Failed,
                message: String::new(),
                url: Some(url),
            });
        }
        state.clone()
    }) {
        events::emit_state(app, &state);
        if state.loading {
            begin_load(app, tab_id);
        }
    }
}

#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_started(app: &AppHandle, tab_id: &str, url: &Url) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    let state = registry.update(tab_id, |tab| {
        tab.provisional_url = Some(url.to_string());
        tab.state.requested_url = url.to_string();
        tab.state.loading = true;
        tab.state.error = None;
        tab.state.clone()
    });
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
    begin_load(app, tab_id);
}

/// The server redirected the navigation in flight: the tab is heading for
/// `url` now, and that is the address an error page must name (and the one
/// a blank substitution stands in for). The engine asks the navigation
/// policy again for the new address, so a site rule still applies to it.
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_redirected(app: &AppHandle, tab_id: &str, url: &Url) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    let state = registry.update(tab_id, |tab| {
        tab.provisional_url = Some(url.to_string());
        tab.state.requested_url = url.to_string();
        tab.state.clone()
    });
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
}

/// A navigation the engine reported as failed (a platform delegate callback,
/// where one exists — wry itself never reports failure).
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
#[derive(Debug, Clone, PartialEq)]
pub struct LoadFailure {
    pub kind: BrowserErrorKind,
    /// The platform's own description, in the system language.
    pub message: String,
    /// The address that failed, when the error names one.
    pub url: Option<String>,
    /// Failed before anything committed (nothing of the new page is showing)
    /// rather than after (the page is up, a later part of the load broke).
    pub provisional: bool,
}

/// Classify a platform load error. `None` means "not a failure of the page":
/// a cancelled navigation (superseded by another, stopped by the user) and a
/// load the host itself redirected to a download or refused by policy both
/// end with an error code that is not the page's fault and must not paint an
/// error page. Domains and codes are Apple's (`NSURLErrorDomain`,
/// `WebKitErrorDomain`); other platforms map their own onto the same kinds.
#[cfg(any(test, all(target_os = "macos", feature = "browser-child")))]
pub fn classify_load_error(domain: &str, code: i64) -> Option<BrowserErrorKind> {
    match domain {
        "NSURLErrorDomain" => match code {
            // NSURLErrorCancelled
            -999 => None,
            // NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed
            -1003 | -1006 => Some(BrowserErrorKind::Dns),
            // NSURLErrorSecureConnectionFailed … NSURLErrorClientCertificateRequired
            -1206..=-1200 => Some(BrowserErrorKind::Tls),
            _ => Some(BrowserErrorKind::Failed),
        },
        // WebKitErrorFrameLoadInterruptedByPolicyChange: the policy delegate
        // (our own navigation handler) cancelled the load, or it became a
        // download. Both are handled where they happen.
        "WebKitErrorDomain" if code == 102 => None,
        _ => Some(BrowserErrorKind::Failed),
    }
}
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_failed(app: &AppHandle, tab_id: &str, failure: LoadFailure) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    let state = registry.update(tab_id, |tab| {
        if failure.provisional {
            tab.provisional_url = None;
        }
        let state = &mut tab.state;
        state.loading = false;
        if failure.provisional {
            let url = failure
                .url
                .clone()
                .filter(|u| !u.is_empty())
                .or_else(|| (!state.requested_url.is_empty()).then(|| state.requested_url.clone()))
                .or_else(|| (!state.url.is_empty()).then(|| state.url.clone()));
            state.error = Some(BrowserErrorInfo {
                kind: failure.kind,
                message: failure.message.clone(),
                url,
            });
        }
        state.clone()
    });
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
}
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_blocked(app: &AppHandle, tab_id: &str, url: &str, reason: NavigationBlockReason) {
    tracing::info!("[browser] tab {tab_id} blocked navigation to {url} ({reason:?})");
    events::emit_navigation_blocked(app, tab_id, url, reason);
}

/// Arm the failed-load watcher for a navigation that is starting now. Called
/// where a load is kicked off (open, address bar, adopted popup) as well as
/// from `page_load`: wry's "started" is WebKit's `didCommitNavigation`, so a
/// navigation that never commits (DNS failure) never reports starting at all.
pub fn begin_load(app: &AppHandle, tab_id: &str) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    if let Some(seq) = registry.update(tab_id, |tab| {
        tab.load_seq += 1;
        tab.load_seq
    }) {
        watch_load(app.clone(), tab_id.to_string(), seq);
    }
}

/// The tab's state once the navigation in flight ended without a page and
/// without a failure of its own — it became a download, or policy refused
/// where it was heading: not loading, no error, and back on the document it
/// is showing (what it "asked for" is no longer coming).
fn settle_without_page(state: &mut crate::browser::types::BrowserTabState) {
    state.loading = false;
    state.error = None;
    state.requested_url = state.url.clone();
}

/// What the load watcher does when the engine has stopped loading and the tab
/// still believes it has a navigation in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadConclusion {
    /// A document is on screen: stop the spinner and leave it there.
    Settle,
    /// Nothing ever arrived — the tab is empty. The error page names this
    /// address.
    Failed(String),
}

fn conclude_load(has_document: bool, state: &BrowserTabState) -> LoadConclusion {
    if has_document && !state.url.is_empty() {
        return LoadConclusion::Settle;
    }
    let url = if state.requested_url.is_empty() {
        state.url.clone()
    } else {
        state.requested_url.clone()
    };
    LoadConclusion::Failed(url)
}

/// The load in flight was ended by policy (WebKit's "frame load interrupted
/// by policy change"): the host refused the address a redirect led to, or
/// the response became a download. Either way no page is coming for it and
/// nothing is wrong with the tab: settle it on the document it shows and
/// retire the watcher, which would otherwise report the address that never
/// arrived as a failed load. Only acts while a provisional load is known to
/// be in flight — the same error also follows a refused NEW navigation, which
/// never started and needs nothing settled.
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn navigation_interrupted(app: &AppHandle, tab_id: &str) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    let state = registry
        .update(tab_id, |tab| {
            tab.provisional_url.take()?;
            tab.load_seq += 1;
            settle_without_page(&mut tab.state);
            Some(tab.state.clone())
        })
        .flatten();
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
}
const LOAD_POLL: Duration = Duration::from_millis(500);
const LOAD_FINISH_GRACE: Duration = Duration::from_millis(300);

/// wry reports navigation start and finish but never failure, so a load that
/// ends without a page would leave `loading: true` forever. Poll the engine's
/// own flag until it clears; if our state is still loading a moment later, the
/// load in flight is over and nobody said so — `conclude_load` decides what
/// that means for the tab. A newer navigation (higher `load_seq`) retires the
/// watcher, and so does a failure the navigation hooks reported (it clears
/// `loading` itself).
fn watch_load(app: AppHandle, tab_id: String, seq: u64) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(LOAD_POLL).await;
            let Some(registry) = app.try_state::<BrowserRegistry>() else {
                return;
            };
            let Some((surface, loading, current)) = registry.update(&tab_id, |tab| {
                (tab.surface.clone(), tab.state.loading, tab.load_seq)
            }) else {
                return;
            };
            if current != seq || !loading {
                return;
            }
            match surface.is_loading() {
                Ok(true) => continue,
                Ok(false) => {}
                // No load state on this surface (owned windows for now).
                Err(_) => return,
            }
            // `didFinish` may still be on its way.
            tokio::time::sleep(LOAD_FINISH_GRACE).await;
            let Some((loading, current)) =
                registry.update(&tab_id, |tab| (tab.state.loading, tab.load_seq))
            else {
                return;
            };
            if current != seq || !loading {
                return;
            }
            let has_document = surface.url().is_ok();
            let next = registry.update(&tab_id, |tab| {
                let state = &mut tab.state;
                // The load in flight is over, whatever became of it. What
                // that means for the tab is `conclude_load`'s to say; its
                // wording, where there is any, is the status layer's, in the
                // user's language.
                match conclude_load(has_document, state) {
                    LoadConclusion::Settle => settle_without_page(state),
                    LoadConclusion::Failed(url) => {
                        state.loading = false;
                        state.error = Some(BrowserErrorInfo {
                            kind: BrowserErrorKind::Failed,
                            message: String::new(),
                            url: Some(url),
                        });
                    }
                }
                state.clone()
            });
            if let Some(next) = next {
                events::emit_state(&app, &next);
            }
            return;
        }
    });
}
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub fn title_changed(app: &AppHandle, tab_id: &str, title: String) {
    let Some(registry) = app.try_state::<BrowserRegistry>() else {
        return;
    };
    let state = registry.update_state(tab_id, |state| state.title = title);
    if let Some(state) = state {
        events::emit_state(app, &state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_first_load_reports_the_document_address() {
        let url = "codeg-doc://preview/index.html";
        let state = BrowserTabState {
            tab_id: "doc".into(),
            owner_window: "main".into(),
            url: String::new(),
            requested_url: url.into(),
            title: String::new(),
            loading: true,
            error: None,
        };
        assert_eq!(
            conclude_load(false, &state),
            LoadConclusion::Failed(url.into())
        );
        assert_eq!(
            conclude_load(
                true,
                &BrowserTabState {
                    url: url.into(),
                    ..state
                }
            ),
            LoadConclusion::Settle
        );
    }

    #[test]
    fn load_errors_classify_by_domain_and_code() {
        use BrowserErrorKind::*;
        assert_eq!(classify_load_error("NSURLErrorDomain", -1006), Some(Dns));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1200), Some(Tls));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1202), Some(Tls));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1206), Some(Tls));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1004), Some(Failed));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1001), Some(Failed));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1009), Some(Failed));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1199), Some(Failed));
        assert_eq!(classify_load_error("NSURLErrorDomain", -1207), Some(Failed));
        // Superseded / stopped / the page navigated again: not an error of
        // the page — and still the end of the load in flight, which is why
        // every one of these is reported as `NavigationEvent::Interrupted`
        // (see `shim::macos::report_failure`) rather than left for the load
        // watcher to notice.
        assert_eq!(classify_load_error("NSURLErrorDomain", -999), None);
        // Cancelled by our own policy handler, or became a download.
        assert_eq!(classify_load_error("WebKitErrorDomain", 102), None);
        assert_eq!(classify_load_error("WebKitErrorDomain", 101), Some(Failed));
        assert_eq!(classify_load_error("WKErrorDomain", 2), Some(Failed));
    }
}
