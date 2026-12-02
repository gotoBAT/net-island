use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::AppHandle;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// 窗口形态：收起 / 状态变化提醒 / 展开详情。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Collapsed,
    Alert,
    Expanded,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layout {
    pub platform: &'static str,
    pub mode: Mode,
    pub pinned: bool,
    pub has_notch: bool,
    pub notch_width: f64,
    pub bar_height: f64,
}

/// 固定后展开面板不会因为鼠标移开 / 失去焦点而收起。
pub static PINNED: AtomicBool = AtomicBool::new(false);

pub fn pinned() -> bool {
    PINNED.load(Ordering::SeqCst)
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

/// 切换窗口形态。必须在主线程调用。
pub fn apply(app: &AppHandle, mode: Mode) -> Option<Layout> {
    #[cfg(target_os = "macos")]
    return macos::apply(app, mode);
    #[cfg(windows)]
    return windows::apply(app, mode);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (app, mode);
        None
    }
}

pub fn current_mode() -> Mode {
    #[cfg(target_os = "macos")]
    return macos::current_mode();
    #[cfg(windows)]
    return windows::current_mode();
    #[cfg(not(any(target_os = "macos", windows)))]
    Mode::Collapsed
}
