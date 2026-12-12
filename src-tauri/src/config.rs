//! 用户配置：保存在应用配置目录下的 config.json，首次运行时自动生成。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Controller {
    /// "auto" | "http" | "unix" | "pipe" | "lanekeep"
    pub kind: String,
    /// http: "http://192.168.1.1:9090"；lanekeep: "http://192.168.1.1"；unix: socket 路径；pipe: "\\\\.\\pipe\\verge-mihomo"
    pub address: String,
    /// mihomo 密钥；lanekeep 可填 "密码"（默认 root）或 "用户名:密码"
    pub secret: String,
}

impl Default for Controller {
    fn default() -> Self {
        Self { kind: "auto".into(), address: String::new(), secret: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Labels {
    pub ok_router: String,
    pub router_direct: String,
    pub not_via_router: String,
    pub backup_tun: String,
    pub proxy_down: String,
    pub router_unreachable: String,
    pub check_error: String,
    pub stale: String,
    pub tun_direct: String,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            ok_router: "{group} · 代理正常".into(),
            router_direct: "可能直连 / 入口不通 · 看面板".into(),
            not_via_router: "没经 R76S · 可能直连".into(),
            backup_tun: "备用 TUN · 代理正常".into(),
            proxy_down: "代理不通".into(),
            router_unreachable: "路由器连不上".into(),
            check_error: "检查出错".into(),
            stale: "超过 {secs} 秒没有新结果".into(),
            tun_direct: "TUN 已开 · 但出口是直连".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// R76S 的局域网 IP；为空表示还没有软路由，只看本机。
    pub router_ip: String,
    /// R76S 上 OpenClash/mihomo 的 controller。
    pub router_controller: Controller,
    /// 本机 Clash Verge / v2rayN(mihomo) 的 controller；auto 自动发现 Clash Verge。
    pub local_controller: Controller,
    /// 链路起点策略组（如 "电脑组"）；为空时自动选。
    pub entry_group: String,
    /// 组名在绿色文案里显示的名字；为空时用 entry_group。
    pub group_label: String,
    pub interval_secs: u64,
    pub stale_secs: u64,
    pub egress_refresh_secs: u64,
    pub foreign_probe: String,
    pub domestic_probe: String,
    /// "状态页" 按钮打开的地址；为空时按钮置灰。
    pub panel_url: String,
    /// macOS 刘海两侧各露出多宽（px）。
    pub notch_wing: f64,
    /// macOS 显示在哪些屏幕："all" 每块屏都显示（无刘海的屏在菜单栏正中）；"notch" 只在刘海屏；"main" 只在主屏。
    pub display: String,
    /// 菜单栏圆点旁显示文字（如“美国 189ms”）。
    pub tray_text: bool,
    pub labels: Labels,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            router_ip: String::new(),
            router_controller: Controller { kind: "http".into(), address: String::new(), secret: String::new() },
            local_controller: Controller::default(),
            entry_group: String::new(),
            group_label: String::new(),
            interval_secs: 10,
            stale_secs: 45,
            egress_refresh_secs: 300,
            foreign_probe: "https://www.gstatic.com/generate_204".into(),
            domestic_probe: "https://www.baidu.com".into(),
            panel_url: String::new(),
            notch_wing: 150.0,
            display: "all".into(),
            tray_text: true,
            labels: Labels::default(),
        }
    }
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    /// 读取配置；文件不存在时写入默认配置。解析失败时返回错误，不覆盖用户文件。
    pub fn load_or_init(dir: &Path) -> anyhow::Result<Config> {
        let p = Self::path(dir);
        if !p.exists() {
            std::fs::create_dir_all(dir)?;
            let c = Config::default();
            std::fs::write(&p, serde_json::to_string_pretty(&c)?)?;
            return Ok(c);
        }
        let text = std::fs::read_to_string(&p)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn router_configured(&self) -> bool {
        !self.router_ip.trim().is_empty()
    }
}
