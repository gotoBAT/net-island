//! Windows：任务栏托盘左边的小胶囊，点击后在任务栏上方展开详情。

use super::{panel_height, pinned, Layout, Mode};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

const PILL_W: f64 = 230.0;
const PILL_H: f64 = 30.0;
const PANEL_W: f64 = 480.0;

static MODE: Mutex<Mode> = Mutex::new(Mode::Collapsed);

pub fn current_mode() -> Mode {
    *MODE.lock().unwrap()
}

fn hwnd(w: &WebviewWindow) -> Option<HWND> {
    Some(HWND(w.hwnd().ok()?.0 as _))
}

fn rect_of(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).ok()? };
    Some(r)
}

/// 任务栏和托盘区域（物理像素）。
fn taskbar() -> Option<(RECT, Option<RECT>)> {
    unsafe {
        let bar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let bar_r = rect_of(bar)?;
        let notify = FindWindowExW(Some(bar), None, w!("TrayNotifyWnd"), None).ok().and_then(rect_of);
        Some((bar_r, notify))
    }
}

pub fn setup(app: &AppHandle) {
    if let Err(e) = super::build_window(app, "island") {
        eprintln!("创建窗口失败：{e}");
        return;
    }
    apply(app, Mode::Collapsed);
    if let Some(w) = app.get_webview_window("island") {
        let _ = w.show();
        // 失去焦点时收起
        let a = app.clone();
        w.on_window_event(move |e| {
            if let tauri::WindowEvent::Focused(false) = e {
                if current_mode() == Mode::Expanded && !pinned() {
                    apply(&a, Mode::Collapsed);
                }
            }
        });
    }
    // 点任务栏会把任务栏提到最前，定时重新置顶；分辨率/任务栏变化时也顺便重新定位。
    let a = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let b = a.clone();
        let _ = a.run_on_main_thread(move || {
            if current_mode() != Mode::Expanded {
                apply(&b, current_mode());
            }
        });
    });
}

pub fn apply(app: &AppHandle, mode: Mode) -> Option<Layout> {
    let expanded = mode == Mode::Expanded;
    let w = app.get_webview_window("island")?;
    let h = hwnd(&w)?;
    let scale = w.scale_factor().unwrap_or(1.0);
    let (pw, ph) = ((PILL_W * scale) as i32, (PILL_H * scale) as i32);
    let (bar, notify) = taskbar()?;
    let bar_h = bar.bottom - bar.top;
    let bar_w = bar.right - bar.left;
    let bottom_bar = bar_w > bar_h && bar.top > 0;

    let (pill_x, pill_y) = if bottom_bar {
        let right = notify.map(|n| n.left).unwrap_or(bar.right - (300.0 * scale) as i32);
        (right - pw - (6.0 * scale) as i32, bar.top + (bar_h - ph) / 2)
    } else {
        // 任务栏不在底部时放在主屏右下角
        let mon = w.current_monitor().ok().flatten()?;
        let s = mon.size();
        (s.width as i32 - pw - 16, s.height as i32 - ph - 64)
    };

    let (x, y, cw, ch) = if expanded {
        let (ew, eh) = ((PANEL_W * scale) as i32, (panel_height() * scale) as i32);
        let x = (pill_x + pw - ew).max(0);
        let y = if bottom_bar { bar.top - eh - (8.0 * scale) as i32 } else { pill_y - eh };
        (x, y, ew, eh)
    } else {
        (pill_x, pill_y, pw, ph)
    };
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, cw, ch, SWP_NOACTIVATE);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    let changed = std::mem::replace(&mut *MODE.lock().unwrap(), mode) != mode;
    let layout = Layout { platform: "windows", mode, pinned: pinned(), has_notch: false, notch_width: 0.0, bar_height: PILL_H, wing_left: 0.0, wing_right: 0.0 };
    if changed || expanded {
        let _ = app.emit_to("island", "layout", layout.clone());
        if expanded {
            let _ = w.set_focus();
        }
    }
    Some(layout)
}
