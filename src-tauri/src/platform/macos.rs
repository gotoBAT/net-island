//! macOS：把窗口贴在刘海上做成“灵动岛”。
//! 收起时只露出刘海左右两侧；状态变化时短暂弹出提醒；鼠标移上去时向下展开。
//! 没有刘海的屏幕（外接显示器）退化为屏幕顶部居中的悬浮胶囊。

use super::{pinned, Layout, Mode};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const EXPANDED_W: f64 = 480.0;
const EXPANDED_H: f64 = 432.0;
const ALERT_EXTRA_W: f64 = 120.0;
const ALERT_EXTRA_H: f64 = 46.0;

static MODE: Mutex<Mode> = Mutex::new(Mode::Collapsed);
static WING: Mutex<f64> = Mutex::new(120.0);
static HOVER: Mutex<Option<(bool, Instant)>> = Mutex::new(None);

pub fn current_mode() -> Mode {
    *MODE.lock().unwrap()
}

fn ns_window(w: &WebviewWindow) -> Option<&'static NSWindow> {
    let ptr = w.ns_window().ok()?;
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { &*(ptr as *const NSWindow) })
}

/// 优先用带刘海的内建屏，否则主屏。
fn target_screen(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let screens = NSScreen::screens(mtm);
    for s in screens.iter() {
        if s.safeAreaInsets().top > 0.0 {
            return Some(s.clone());
        }
    }
    NSScreen::mainScreen(mtm)
}

struct Geo {
    screen: NSRect,
    notch_w: f64,
    bar_h: f64,
    has_notch: bool,
}

fn geometry(mtm: MainThreadMarker) -> Option<Geo> {
    let s = target_screen(mtm)?;
    let f = s.frame();
    let top = s.safeAreaInsets().top;
    if top > 0.0 {
        let l = s.auxiliaryTopLeftArea();
        let r = s.auxiliaryTopRightArea();
        let notch_w = (f.size.width - l.size.width - r.size.width).max(0.0);
        Some(Geo { screen: f, notch_w, bar_h: top, has_notch: true })
    } else {
        let vis = s.visibleFrame();
        let bar = (f.origin.y + f.size.height) - (vis.origin.y + vis.size.height);
        Some(Geo { screen: f, notch_w: 0.0, bar_h: if bar > 0.0 { bar } else { 24.0 }, has_notch: false })
    }
}

/// 常驻小组件不能被 App Nap / WebKit 后台节流，否则长时间运行后
/// 窗口尺寸变了但网页内容不重绘。
fn keep_awake(w: &WebviewWindow) {
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

    let info = NSProcessInfo::processInfo();
    let token = info.beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep | NSActivityOptions::LatencyCritical,
        &NSString::from_str("NetIsland 状态小组件需要保持实时刷新"),
    );
    // 整个进程生命周期内保持，故意不释放。
    std::mem::forget::<Retained<ProtocolObject<dyn NSObjectProtocol>>>(token);

    let _ = w.with_webview(|wv| unsafe {
        let view = wv.inner() as *mut AnyObject;
        let Some(view) = view.as_ref() else { return };
        let config: *mut AnyObject = msg_send![view, configuration];
        let Some(config) = config.as_ref() else { return };
        let prefs: *mut AnyObject = msg_send![config, preferences];
        let Some(prefs) = prefs.as_ref() else { return };
        // WKInactiveSchedulingPolicyNone = 2（macOS 14+）
        let ok: bool = msg_send![prefs, respondsToSelector: sel!(setInactiveSchedulingPolicy:)];
        if ok {
            let _: () = msg_send![prefs, setInactiveSchedulingPolicy: 2isize];
        }
    });
}

pub fn setup(app: &AppHandle, wing: f64) {
    *WING.lock().unwrap() = wing;
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    let Some(w) = app.get_webview_window("island") else { return };
    keep_awake(&w);
    if let Some(ns) = ns_window(&w) {
        // 高于菜单栏（mainMenu = 24），这样才能盖在刘海区域上。
        ns.setLevel(27);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
    }
    apply(app, Mode::Collapsed);
    let _ = w.show();
    spawn_hover_watch(app.clone());
}

/// 计算并应用窗口位置；必须在主线程调用。
pub fn apply(app: &AppHandle, mode: Mode) -> Option<Layout> {
    let mtm = MainThreadMarker::new()?;
    let w = app.get_webview_window("island")?;
    let ns = ns_window(&w)?;
    let g = geometry(mtm)?;
    let wing = *WING.lock().unwrap();
    let base_w = if g.has_notch { g.notch_w + 2.0 * wing } else { 2.0 * wing + 40.0 };
    let (width, height) = match mode {
        Mode::Expanded => (EXPANDED_W.max(base_w), EXPANDED_H),
        Mode::Alert => (base_w + ALERT_EXTRA_W, g.bar_h + ALERT_EXTRA_H),
        Mode::Collapsed => (base_w, g.bar_h),
    };
    let top = g.screen.origin.y + g.screen.size.height;
    let frame = NSRect::new(
        NSPoint::new(g.screen.origin.x + (g.screen.size.width - width) / 2.0, top - height),
        NSSize::new(width, height),
    );
    ns.setFrame_display(frame, true);
    *MODE.lock().unwrap() = mode;
    let layout = Layout {
        platform: "macos",
        mode,
        pinned: pinned(),
        has_notch: g.has_notch,
        notch_width: g.notch_w,
        bar_height: g.bar_h,
    };
    let _ = app.emit("layout", layout.clone());
    Some(layout)
}

/// 用轮询鼠标位置实现悬停展开：非激活窗口里 WebView 收不到可靠的 hover 事件。
fn spawn_hover_watch(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(120));
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(w) = a.get_webview_window("island") else { return };
            let Some(ns) = ns_window(&w) else { return };
            let p = NSEvent::mouseLocation();
            let f = ns.frame();
            let inside = p.x >= f.origin.x
                && p.x <= f.origin.x + f.size.width
                && p.y >= f.origin.y
                && p.y <= f.origin.y + f.size.height + 2.0;
            let mode = current_mode();
            let mut h = HOVER.lock().unwrap();
            let since = match *h {
                Some((was, t)) if was == inside => t,
                _ => {
                    *h = Some((inside, Instant::now()));
                    return;
                }
            };
            let dwell = since.elapsed();
            drop(h);
            if inside && mode != Mode::Expanded && dwell >= Duration::from_millis(150) {
                apply(&a, Mode::Expanded);
            } else if !inside && mode == Mode::Expanded && !pinned() && dwell >= Duration::from_millis(450) {
                apply(&a, Mode::Collapsed);
            }
        });
    });
}
