//! 本地 HTML 预览事件。

use super::doc_guest::DocGuestState;
use super::types::{
    BrowserClosedPayload, BrowserNavigationBlockedPayload, BrowserTabState, NavigationBlockReason,
    CLOSED_EVENT, DOC_STATE_EVENT, NAVIGATION_BLOCKED_EVENT, STATE_EVENT,
};
use crate::web::event_bridge::{emit_event, EventEmitter};
use tauri::AppHandle;

pub fn emit_state(app: &AppHandle, state: &BrowserTabState) {
    emit_event(&EventEmitter::from_app(app), STATE_EVENT, state);
}

pub fn emit_closed(app: &AppHandle, tab_id: &str) {
    emit_event(
        &EventEmitter::from_app(app),
        CLOSED_EVENT,
        BrowserClosedPayload {
            tab_id: tab_id.to_owned(),
        },
    );
}

pub fn emit_navigation_blocked(
    app: &AppHandle,
    tab_id: &str,
    url: &str,
    reason: NavigationBlockReason,
) {
    emit_event(
        &EventEmitter::from_app(app),
        NAVIGATION_BLOCKED_EVENT,
        BrowserNavigationBlockedPayload {
            tab_id: tab_id.to_string(),
            url: url.to_string(),
            reason,
        },
    );
}

pub fn emit_doc_state(app: &AppHandle, state: &DocGuestState) {
    emit_event(&EventEmitter::from_app(app), DOC_STATE_EVENT, state);
}
