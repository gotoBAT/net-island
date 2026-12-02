mod checker;
mod config;
mod platform;
mod state;

use checker::{Engine, Report};
use config::Config;
use state::Color;
use std::sync::Arc;
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

type Eng<'a> = State<'a, Arc<Engine>>;

#[tauri::command]
async fn get_report(engine: Eng<'_>) -> Result<Option<Report>, String> {
    Ok(engine.last.lock().await.clone())
}

/// 切换窗口形态。mode 为空时按当前形态重新布局（前端启动时用）。
#[tauri::command]
fn set_mode(app: AppHandle, window: tauri::WebviewWindow, mode: Option<platform::Mode>) {
    let label = window.label().to_string();
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        let m = mode.unwrap_or_else(|| platform::current_mode(&label));
        platform::apply(&a, &label, m);
    });
}

/// 前端按内容测量面板高度后上报；上报的窗口如果正展开着，立即按新高度重排。
/// （多块屏共用一个高度，所以每个窗口都要各自重排，不能只看高度有没有变。）
#[tauri::command]
fn set_panel_height(app: AppHandle, window: tauri::WebviewWindow, height: f64) {
    *platform::PANEL_HEIGHT.lock().unwrap() = height.clamp(220.0, 640.0).round();
    if platform::current_mode(window.label()) == platform::Mode::Expanded {
        set_mode(app, window, None);
    }
}

#[tauri::command]
fn set_wing(app: AppHandle, left: f64, right: f64) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || platform::set_wing(&a, left, right));
}

#[tauri::command]
fn set_pinned(app: AppHandle, window: tauri::WebviewWindow, pinned: bool) {
    platform::PINNED.store(pinned, std::sync::atomic::Ordering::SeqCst);
    set_mode(app, window, None);
}

/// 对一个策略组里的所有节点测延迟（只读，不切换节点）。
#[tauri::command]
async fn test_group(engine: Eng<'_>, group: String) -> Result<std::collections::HashMap<String, u64>, String> {
    let client = engine.active_client().await.ok_or("没有可用的 controller")?;
    let url = engine.config.lock().await.foreign_probe.clone();
    match client.group_delay(&group, &url, 5000).await {
        Ok(m) => Ok(m),
        // 老版本内核没有 /group/{name}/delay，退回逐个测。
        Err(_) => {
            let proxies = client.proxies().await.map_err(|e| e.to_string())?;
            let names = proxies.get(&group).map(|g| g.all.clone()).unwrap_or_default();
            let mut out = std::collections::HashMap::new();
            for n in names {
                if let Ok(d) = client.delay(&n, &url, 5000).await {
                    out.insert(n, d);
                }
            }
            Ok(out)
        }
    }
}

/// 前端报错转发到后端日志（stderr）。
#[tauri::command]
fn js_log(msg: String) {
    eprintln!("[js] {msg}");
}

#[tauri::command]
fn check_now(engine: Eng<'_>) {
    engine.wake.notify_one();
}

#[tauri::command]
async fn retest_egress(engine: Eng<'_>) -> Result<(), String> {
    engine.request_egress().await;
    Ok(())
}

/// 切换策略组节点。只由用户在面板上点击触发。
#[tauri::command]
async fn select_proxy(engine: Eng<'_>, group: String, name: String) -> Result<(), String> {
    let client = engine.active_client().await.ok_or("没有可用的 controller")?;
    client.select(&group, &name).await.map_err(|e| e.to_string())?;
    engine.request_egress().await;
    Ok(())
}

#[tauri::command]
async fn open_panel(app: AppHandle, engine: Eng<'_>) -> Result<(), String> {
    let url = engine.config.lock().await.panel_url.clone();
    if url.is_empty() {
        return Err("配置里没有 panel_url".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

fn config_dir(app: &AppHandle) -> std::path::PathBuf {
    app.path().app_config_dir().expect("config dir")
}

fn dot_icon(c: Color) -> Image<'static> {
    let (r, g, b) = match c {
        Color::Green => (0x34, 0xc7, 0x59),
        Color::Red => (0xff, 0x3b, 0x30),
        Color::Yellow => (0xff, 0xcc, 0x00),
        Color::Blue => (0x0a, 0x84, 0xff),
        Color::Gray => (0x8e, 0x8e, 0x93),
    };
    const N: u32 = 32;
    let mut px = vec![0u8; (N * N * 4) as usize];
    let c0 = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let d = ((x as f32 - c0).powi(2) + (y as f32 - c0).powi(2)).sqrt();
            let a = (11.5 - d).clamp(0.0, 1.0);
            let i = ((y * N + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[r, g, b, (a * 255.0) as u8]);
        }
    }
    Image::new_owned(px, N, N)
}

fn build_tray(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let check = MenuItem::with_id(app, "check", "立即检测", true, None::<&str>)?;
    let egress = MenuItem::with_id(app, "egress", "重测出口", true, None::<&str>)?;
    let open_cfg = MenuItem::with_id(app, "open_config", "打开配置文件…", true, None::<&str>)?;
    let reload = MenuItem::with_id(app, "reload", "重新加载配置", true, None::<&str>)?;
    let auto = CheckMenuItem::with_id(app, "autostart", "开机自启", true, autostart_on, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 NetIsland", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&check, &egress, &sep()?, &open_cfg, &reload, &auto, &sep()?, &quit])?;

    TrayIconBuilder::with_id("main")
        .icon(dot_icon(Color::Gray))
        .tooltip("NetIsland")
        .menu(&menu)
        .on_menu_event(move |app, ev| {
            let engine = app.state::<Arc<Engine>>().inner().clone();
            match ev.id().as_ref() {
                "check" => engine.wake.notify_one(),
                "egress" => {
                    tauri::async_runtime::spawn(async move { engine.request_egress().await });
                }
                "open_config" => {
                    let p = Config::path(&config_dir(app));
                    let _ = app.opener().open_path(p.to_string_lossy(), None::<&str>);
                }
                "reload" => {
                    let dir = config_dir(app);
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        match Config::load_or_init(&dir) {
                            Ok(c) => {
                                *engine.config.lock().await = c;
                                engine.request_egress().await;
                            }
                            Err(e) => {
                                let _ = app.emit("toast", format!("配置文件有误：{e}"));
                            }
                        }
                    });
                }
                "autostart" => {
                    let al = app.autolaunch();
                    let _ = if al.is_enabled().unwrap_or(false) { al.disable() } else { al.enable() };
                }
                "quit" => app.exit(0),
                _ => {}
            }
        })
        .build(app)
}

/// 菜单栏圆点旁的短文字：正常时“美国 189ms”，异常时“代理不通”等。
fn tray_title(r: &Report) -> String {
    use state::Code::*;
    let short = match r.status.code {
        OkRouter | BackupTun => None,
        RouterDirect | NotViaRouter => Some("可能直连"),
        TunDirect => Some("出口直连"),
        ProxyDown => Some("代理不通"),
        RouterUnreachable => Some("路由器连不上"),
        Offline => Some("网络不通"),
        CheckError => Some("检查出错"),
    };
    if let Some(t) = short {
        return t.to_string();
    }
    // “🇺🇸 洛杉矶”：国旗表明国家，文字只放城市；没有城市时用州/省或国家名。
    let country = r
        .egress
        .as_ref()
        .map(|e| {
            let name = country_zh(&e.country_code).map(str::to_string).unwrap_or_else(|| e.country.clone());
            let place = [&e.city, &e.region].into_iter().find(|x| !x.is_empty()).cloned().unwrap_or(name);
            match flag_emoji(&e.country_code) {
                Some(f) => format!("{f} {place}"),
                None => place,
            }
        })
        .unwrap_or_default();
    match r.foreign_ms {
        Some(ms) if !country.is_empty() => format!("{country} {ms}ms"),
        Some(ms) => format!("{ms}ms"),
        None => country,
    }
}

fn flag_emoji(code: &str) -> Option<String> {
    let c = code.trim().to_ascii_uppercase();
    if c.len() != 2 || !c.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(c.chars().map(|ch| char::from_u32(0x1F1E6 + (ch as u32 - 'A' as u32)).unwrap()).collect())
}

fn country_zh(code: &str) -> Option<&'static str> {
    Some(match code.to_ascii_uppercase().as_str() {
        "CN" => "中国", "HK" => "香港", "TW" => "台湾", "MO" => "澳门", "JP" => "日本", "KR" => "韩国",
        "SG" => "新加坡", "US" => "美国", "CA" => "加拿大", "GB" => "英国", "DE" => "德国", "FR" => "法国",
        "NL" => "荷兰", "IN" => "印度", "AU" => "澳洲", "RU" => "俄罗斯", "MY" => "马来西亚", "TH" => "泰国",
        "VN" => "越南", "PH" => "菲律宾", "ID" => "印尼", "TR" => "土耳其", "AE" => "阿联酋", "IT" => "意大利",
        "ES" => "西班牙", "CH" => "瑞士", "SE" => "瑞典", "BR" => "巴西", "AR" => "阿根廷", "IL" => "以色列",
        _ => return None,
    })
}

async fn check_loop(app: AppHandle, engine: Arc<Engine>, tray: Option<TrayIcon>) {
    let mut last_color = None;
    // NETISLAND_DEMO_ALERT=1：第 2 轮假装状态变化，用来预览提醒效果（不影响网络）。
    let demo_alert = std::env::var("NETISLAND_DEMO_ALERT").is_ok();
    let mut round = 0u64;
    loop {
        round += 1;
        let mut report = engine.run_once().await;
        if demo_alert && round == 2 {
            report.changed = true;
        }
        let _ = app.emit("report", &report);
        #[cfg(debug_assertions)]
        eprintln!("[report] {}", serde_json::to_string(&report).unwrap_or_default());
        if let Some(t) = &tray {
            if last_color != Some(report.status.color) {
                let _ = t.set_icon(Some(dot_icon(report.status.color)));
                last_color = Some(report.status.color);
            }
            let _ = t.set_tooltip(Some(format!("NetIsland · {}", report.status.text)));
            let show_text = engine.config.lock().await.tray_text;
            let _ = t.set_title(show_text.then(|| tray_title(&report)));
        }
        let interval = engine.config.lock().await.interval_secs.max(3);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
            _ = engine.wake.notified() => {}
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .setup(|app| {
            let handle = app.handle().clone();
            let cfg = Config::load_or_init(&config_dir(&handle)).unwrap_or_else(|e| {
                eprintln!("config.json 解析失败，本次使用默认配置：{e}");
                Config::default()
            });
            let wing = cfg.notch_wing;
            let display = cfg.display.clone();
            let engine = Engine::new(cfg);
            app.manage(engine.clone());
            let tray = build_tray(&handle).map_err(|e| eprintln!("托盘创建失败：{e}")).ok();
            platform::setup(&handle, wing, &display);
            tauri::async_runtime::spawn(check_loop(handle, engine, tray));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_report,
            js_log,
            set_mode,
            set_pinned,
            set_panel_height,
            set_wing,
            test_group,
            check_now,
            retest_egress,
            select_proxy,
            open_panel
        ])
        .run(tauri::generate_context!())
        .expect("error while running NetIsland");
}
