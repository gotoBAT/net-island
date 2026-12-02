use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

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
    /// 刘海左右两侧的宽度（左右按各自内容定宽，不对称）。
    pub wing_left: f64,
    pub wing_right: f64,
}

/// 展开面板的高度（逻辑像素），由前端按内容测量后上报。
pub static PANEL_HEIGHT: std::sync::Mutex<f64> = std::sync::Mutex::new(420.0);

pub fn panel_height() -> f64 {
    *PANEL_HEIGHT.lock().unwrap()
}

/// 固定后展开面板不会因为鼠标移开 / 失去焦点而收起。
pub static PINNED: AtomicBool = AtomicBool::new(false);

pub fn pinned() -> bool {
    PINNED.load(Ordering::SeqCst)
}

/// 创建一个灵动岛窗口（无边框、透明、置顶、不抢焦点）。
pub fn build_window(app: &AppHandle, label: &str) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title("NetIsland")
        .inner_size(320.0, 34.0)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .focused(false)
        .visible(false)
        .accept_first_mouse(true)
        .build()
}

/// display: "all" 每块屏一个；"notch" 只在刘海屏；"main" 只在主屏。
pub fn setup(app: &AppHandle, wing: f64, display: &str) {
    #[cfg(target_os = "macos")]
    macos::setup(app, wing, display);
    #[cfg(windows)]
    {
        let _ = (wing, display);
        windows::setup(app);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (wing, display);
        if let Ok(w) = build_window(app, "island") {
            let _ = w.show();
        }
    }
}

/// 切换某个窗口的形态。必须在主线程调用。
pub fn apply(app: &AppHandle, label: &str, mode: Mode) -> Option<Layout> {
    #[cfg(target_os = "macos")]
    return macos::apply(app, label, mode);
    #[cfg(windows)]
    {
        let _ = label;
        return windows::apply(app, mode);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (app, label, mode);
        None
    }
}

pub fn current_mode(label: &str) -> Mode {
    #[cfg(target_os = "macos")]
    return macos::current_mode(label);
    #[cfg(windows)]
    {
        let _ = label;
        return windows::current_mode();
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = label;
        Mode::Collapsed
    }
}

/// 刘海两侧宽度（macOS）或任务栏胶囊宽度（Windows）。必须在主线程调用。
pub fn set_wing(app: &AppHandle, left: f64, right: f64) {
    #[cfg(target_os = "macos")]
    macos::set_wing(app, left, right);
    #[cfg(windows)]
    {
        let _ = right;
        windows::set_pill_width(app, left);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (app, left, right);
}
