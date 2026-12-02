//! 平台 WebView 的导航回调与截图。
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

use super::hooks::LoadFailure;
use std::sync::Arc;

pub enum NavigationEvent {
    Started(String),
    Redirected(String),
    Interrupted,
    Failed(LoadFailure),
}

pub type NavigationSink = Arc<dyn Fn(NavigationEvent) + Send + Sync>;
