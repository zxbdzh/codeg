//! 本地 HTML 预览及旧会话内容的兼容标记。
#[cfg(feature = "tauri-runtime")]
pub mod doc_guest;
#[cfg(feature = "tauri-runtime")]
pub mod events;
#[cfg(feature = "tauri-runtime")]
pub mod hooks;
#[cfg(feature = "tauri-runtime")]
pub mod registry;
#[cfg(all(
    feature = "tauri-runtime",
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub mod shim;
#[cfg(feature = "tauri-runtime")]
pub mod surface;
#[cfg(all(
    feature = "tauri-runtime",
    feature = "browser-child",
    any(target_os = "macos", target_os = "windows")
))]
pub mod surface_child;
pub mod types;
#[cfg(feature = "tauri-runtime")]
pub use doc_guest::DocGuests;
#[cfg(feature = "tauri-runtime")]
pub use registry::BrowserRegistry;

#[cfg(test)]
mod tests {
    // HTML 文件的脚本没有访问 Tauri IPC 的权限。
    #[test]
    fn document_guest_labels_are_absent_from_every_capability() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut checked = 0;
        for entry in std::fs::read_dir(&dir).expect("capabilities dir") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
            for key in ["windows", "webviews"] {
                let scoped = json[key].as_array().cloned().unwrap_or_default();
                for pattern in scoped.iter().filter_map(|w| w.as_str()) {
                    assert_ne!(
                        pattern,
                        "*",
                        "{}: a bare wildcard in {key} covers document guests",
                        path.display()
                    );
                    assert_ne!(
                        pattern,
                        "**",
                        "{}: a bare wildcard in {key} covers document guests",
                        path.display()
                    );
                    {
                        let forbidden = "codeg-doc-";
                        assert!(
                            !pattern.starts_with(forbidden),
                            "{}: capability {key} pattern {pattern:?} grants IPC to a document guest",
                            path.display()
                        );
                    }
                }
            }
            checked += 1;
        }
        assert!(checked >= 1, "no capability files found");
    }
}
