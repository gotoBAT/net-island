//! macOS：每块屏幕一个“灵动岛”。
//! - 有刘海的屏：贴在刘海两侧；
//! - 没刘海的屏（外接显示器）：菜单栏正中的黑色胶囊。
//! 收起 / 状态变化提醒 / 悬停展开 三种形态；插拔显示器、改分辨率时自动增删窗口。

use super::{build_window, panel_height, pinned, Layout, Mode};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::collections::HashMap;
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const EXPANDED_W: f64 = 480.0;
const ALERT_EXTRA_W: f64 = 120.0;
const ALERT_EXTRA_H: f64 = 46.0;
const LABEL_PREFIX: &str = "island-";

#[derive(Debug, Clone, Copy, PartialEq)]
struct Geo {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    notch_w: f64,
    bar_h: f64,
    has_notch: bool,
}

struct State {
    wing_l: f64,
    wing_r: f64,
    display: String,
    screens: HashMap<String, Geo>,
    modes: HashMap<String, Mode>,
    hover: HashMap<String, (bool, Instant)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    f(g.as_mut().expect("macos platform not set up"))
}

pub fn current_mode(label: &str) -> Mode {
    with_state(|s| s.modes.get(label).copied().unwrap_or(Mode::Collapsed))
}

fn ns_window(w: &WebviewWindow) -> Option<&'static NSWindow> {
    let ptr = w.ns_window().ok()?;
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { &*(ptr as *const NSWindow) })
}

fn geo_of(s: &NSScreen) -> Geo {
    let f = s.frame();
    let top = s.safeAreaInsets().top;
    let (notch_w, bar_h, has_notch) = if top > 0.0 {
        let l = s.auxiliaryTopLeftArea();
        let r = s.auxiliaryTopRightArea();
        ((f.size.width - l.size.width - r.size.width).max(0.0), top, true)
    } else {
        let vis = s.visibleFrame();
        let bar = (f.origin.y + f.size.height) - (vis.origin.y + vis.size.height);
        // 菜单栏自动隐藏时 visibleFrame 顶部没有空隙，用默认高度。
        (0.0, if bar > 4.0 { bar } else { 24.0 }, false)
    };
    Geo { x: f.origin.x, y: f.origin.y, w: f.size.width, h: f.size.height, notch_w, bar_h, has_notch }
}

/// 按配置挑出要显示的屏幕，返回 (窗口 label, 几何信息)。
fn wanted_screens(mtm: MainThreadMarker, display: &str) -> Vec<(String, Geo)> {
    let all: Vec<Retained<NSScreen>> = NSScreen::screens(mtm).iter().map(|s| s.clone()).collect();
    let mut picked: Vec<Geo> = match display {
        "notch" => all.iter().map(|s| geo_of(s)).filter(|g| g.has_notch).collect(),
        "main" => all.first().map(|s| vec![geo_of(s)]).unwrap_or_default(),
        _ => all.iter().map(|s| geo_of(s)).collect(),
    };
    if picked.is_empty() {
        picked = all.first().map(|s| vec![geo_of(s)]).unwrap_or_default();
    }
    picked
        .into_iter()
        .map(|g| (format!("{LABEL_PREFIX}{}x{}", g.x as i64, g.y as i64), g))
        .collect()
}

/// 常驻小组件不能被 App Nap / WebKit 后台节流，否则长时间运行后
/// 窗口尺寸变了但网页内容不重绘。
fn keep_awake(w: &WebviewWindow) {
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep | NSActivityOptions::LatencyCritical,
            &NSString::from_str("NetIsland 状态小组件需要保持实时刷新"),
        );
        // 整个进程生命周期内保持，故意不释放。
        std::mem::forget::<Retained<ProtocolObject<dyn NSObjectProtocol>>>(token);
    });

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

fn configure(w: &WebviewWindow) {
    keep_awake(w);
    if let Some(ns) = ns_window(w) {
        // 高于菜单栏（mainMenu = 24），这样才能盖在刘海 / 菜单栏上。
        ns.setLevel(27);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
    }
}

pub fn setup(app: &AppHandle, wing: f64, display: &str) {
    *STATE.lock().unwrap() = Some(State {
        wing_l: wing,
        wing_r: wing,
        display: display.to_string(),
        screens: HashMap::new(),
        modes: HashMap::new(),
        hover: HashMap::new(),
    });
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    reconcile(app);
    spawn_watchers(app.clone());
}

/// 让窗口集合和当前屏幕一致：缺的建、多的关、几何变了的重新布局。必须在主线程调用。
fn reconcile(app: &AppHandle) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let display = with_state(|s| s.display.clone());
    let wanted = wanted_screens(mtm, &display);

    // 关掉不再需要的窗口
    for (label, w) in app.webview_windows() {
        if label.starts_with(LABEL_PREFIX) && !wanted.iter().any(|(l, _)| *l == label) {
            let _ = w.destroy();
            with_state(|s| {
                s.screens.remove(&label);
                s.modes.remove(&label);
                s.hover.remove(&label);
            });
        }
    }

    for (label, geo) in wanted {
        let old = with_state(|s| s.screens.insert(label.clone(), geo));
        match app.get_webview_window(&label) {
            None => match build_window(app, &label) {
                Ok(w) => {
                    configure(&w);
                    // NETISLAND_DEMO_EXPANDED=1：启动即展开并固定，用于截图预览。
                    let demo = std::env::var("NETISLAND_DEMO_EXPANDED").is_ok();
                    if demo {
                        super::PINNED.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    apply(app, &label, if demo { Mode::Expanded } else { Mode::Collapsed });
                    let _ = w.show();
                }
                Err(e) => eprintln!("创建窗口 {label} 失败：{e}"),
            },
            Some(_) if old != Some(geo) => {
                apply(app, &label, current_mode(&label));
            }
            Some(_) => {}
        }
    }
}

/// 前端按内容测出刘海两侧需要的宽度；变化时重排所有收起 / 提醒态的窗口。
pub fn set_wing(app: &AppHandle, left: f64, right: f64) {
    let (l, r) = (left.clamp(48.0, 240.0), right.clamp(48.0, 240.0));
    let changed = with_state(|s| {
        let c = (s.wing_l - l).abs() >= 1.0 || (s.wing_r - r).abs() >= 1.0;
        s.wing_l = l;
        s.wing_r = r;
        c
    });
    if !changed {
        return;
    }
    let labels: Vec<String> = with_state(|s| s.screens.keys().cloned().collect());
    for l in labels {
        let m = current_mode(&l);
        if m != Mode::Expanded {
            apply(app, &l, m);
        }
    }
}

/// 计算并应用某个窗口的位置；必须在主线程调用。
pub fn apply(app: &AppHandle, label: &str, mode: Mode) -> Option<Layout> {
    let w = app.get_webview_window(label)?;
    let ns = ns_window(&w)?;
    let (g, wl, wr) = with_state(|s| (s.screens.get(label).copied(), s.wing_l, s.wing_r));
    let g = g?;
    let gap = if g.has_notch { g.notch_w } else { 24.0 };
    let base_w = wl + gap + wr;
    let center = g.x + g.w / 2.0;
    // 收起态左右不对称：刘海（或中缝）始终居中，左边宽 wl、右边宽 wr。
    let (x, width, height) = match mode {
        Mode::Expanded => {
            let w = EXPANDED_W.max(base_w);
            (center - w / 2.0, w, panel_height())
        }
        Mode::Alert => {
            let w = base_w.max(wl.max(wr) * 2.0 + gap) + ALERT_EXTRA_W;
            (center - w / 2.0, w, g.bar_h + ALERT_EXTRA_H)
        }
        Mode::Collapsed => (center - gap / 2.0 - wl, base_w, g.bar_h),
    };
    let top = g.y + g.h;
    let frame = NSRect::new(NSPoint::new(x, top - height), NSSize::new(width, height));
    ns.setFrame_display(frame, true);
    with_state(|s| s.modes.insert(label.to_string(), mode));
    let layout = Layout {
        platform: "macos",
        mode,
        pinned: pinned(),
        has_notch: g.has_notch,
        notch_width: gap,
        bar_height: g.bar_h,
        wing_left: wl,
        wing_right: wr,
    };
    let _ = app.emit_to(label, "layout", layout.clone());
    Some(layout)
}

fn spawn_watchers(app: AppHandle) {
    // 悬停：轮询鼠标位置（非激活窗口里 WebView 收不到可靠的 hover 事件）。
    let a = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(120));
        let b = a.clone();
        let _ = a.run_on_main_thread(move || hover_tick(&b));
    });
    // 显示器插拔 / 分辨率变化。
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let b = app.clone();
        let _ = app.run_on_main_thread(move || reconcile(&b));
    });
}

fn hover_tick(app: &AppHandle) {
    let p = NSEvent::mouseLocation();
    let labels: Vec<String> = with_state(|s| s.screens.keys().cloned().collect());
    for label in labels {
        let Some(w) = app.get_webview_window(&label) else { continue };
        let Some(ns) = ns_window(&w) else { continue };
        let f = ns.frame();
        let inside = p.x >= f.origin.x
            && p.x <= f.origin.x + f.size.width
            && p.y >= f.origin.y
            && p.y <= f.origin.y + f.size.height + 2.0;
        let mode = current_mode(&label);
        let dwell = with_state(|s| match s.hover.get(&label) {
            Some((was, t)) if *was == inside => Some(t.elapsed()),
            _ => {
                s.hover.insert(label.clone(), (inside, Instant::now()));
                None
            }
        });
        let Some(dwell) = dwell else { continue };
        if inside && mode != Mode::Expanded && dwell >= Duration::from_millis(150) {
            apply(app, &label, Mode::Expanded);
        } else if !inside && mode == Mode::Expanded && !pinned() && dwell >= Duration::from_millis(450) {
            apply(app, &label, Mode::Collapsed);
        }
    }
}
