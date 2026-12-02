//! HTML 预览只支持原生子 WebView，其他构建由前端使用内嵌预览。
#[cfg(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub use super::surface_child::ChildHandle as BrowserSurface;

#[cfg(not(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
)))]
#[derive(Clone)]
pub struct BrowserSurface;

#[cfg(not(all(
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
)))]
impl BrowserSurface {
    pub fn reload(&self) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn navigate(&self, _url: tauri::Url) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn url(&self) -> Result<String, &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn is_loading(&self) -> Result<bool, &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn sync_geometry(&self) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn show(&self) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn hide(&self) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn close(&self) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
    pub fn snapshot_jpeg(
        &self,
        _quality: f64,
        _callback: impl Fn(Result<(Vec<u8>, u32, u32), String>) + Send + 'static,
    ) -> Result<(), &'static str> {
        Err("HTML guest unavailable")
    }
}
