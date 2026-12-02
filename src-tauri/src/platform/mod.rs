use serde::Serialize;
use tauri::AppHandle;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Serialize)]
pub struct Layout {
    pub platform: &'static str,
    pub expanded: bool,
    pub has_notch: bool,
    pub notch_width: f64,
    pub bar_height: f64,
}

pub fn setup(app: &AppHandle, wing: f64) {
    #[cfg(target_os = "macos")]
    macos::setup(app, wing);
    #[cfg(windows)]
    {
        let _ = wing;
        windows::setup(app);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        use tauri::Manager;
        let _ = wing;
        if let Some(w) = app.get_webview_window("island") {
            let _ = w.show();
        }
    }
}

/// 展开 / 收起。必须在主线程调用。
pub fn apply(app: &AppHandle, expanded: bool) -> Option<Layout> {
    #[cfg(target_os = "macos")]
    return macos::apply(app, expanded);
    #[cfg(windows)]
    return windows::apply(app, expanded);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (app, expanded);
        None
    }
}
