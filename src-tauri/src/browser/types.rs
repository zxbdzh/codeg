//! 本地 HTML 原生预览的消息结构。

// 已保存的旧聊天记录继续使用此标记识别网页交接内容。
pub const HANDOFF_BLOCK_HEADER: &str = "Captured from a web page in the built-in browser";

#[cfg(feature = "tauri-runtime")]
mod document {
    use serde::{Deserialize, Serialize};

    /// 原生窗口内的逻辑像素坐标；前端须将 CSS 像素乘 devicePixelRatio，再除以窗口
    /// DPI 缩放，避免 Windows 文字缩放或 WebView 页面缩放导致网页越出占位区域。
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct Bounds {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum BrowserErrorKind {
        Dns,
        Tls,
        Failed,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BrowserErrorInfo {
        pub kind: BrowserErrorKind,
        pub message: String,
        pub url: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BrowserTabState {
        pub tab_id: String,
        pub owner_window: String,
        pub url: String,
        pub requested_url: String,
        pub title: String,
        pub loading: bool,
        pub error: Option<BrowserErrorInfo>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BrowserCapabilities {
        pub doc_guest: bool,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct FrozenFrame {
        /// `image/jpeg`.
        pub mime: String,
        /// Base64 of the encoded image.
        pub data: String,
        pub width: u32,
        pub height: u32,
    }

    pub const STATE_EVENT: &str = "browser://state";
    pub const CLOSED_EVENT: &str = "browser://closed";
    pub const NAVIGATION_BLOCKED_EVENT: &str = "browser://navigation-blocked";
    pub const DOC_STATE_EVENT: &str = "browser://doc-state";

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum NavigationBlockReason {
        Scheme,
        External,
        Download,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BrowserNavigationBlockedPayload {
        pub tab_id: String,
        pub url: String,
        pub reason: NavigationBlockReason,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BrowserClosedPayload {
        pub tab_id: String,
    }
}

#[cfg(feature = "tauri-runtime")]
pub use document::*;
