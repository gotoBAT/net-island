//! 状态判定：把一轮检测的原始结果（Snapshot）映射成颜色和文案。
//! 纯函数，不做 IO，方便单测。

use crate::config::Labels;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Green,
    Red,
    Yellow,
    Blue,
    Gray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    OkRouter,
    RouterDirect,
    NotViaRouter,
    BackupTun,
    TunDirect,
    ProxyDown,
    RouterUnreachable,
    Offline,
    CheckError,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub color: Color,
    pub code: Code,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// 检测过程本身出了错（不是网络不通，而是程序没法完成检测）。
    pub error: Option<String>,
    /// 默认网关就是配置的 R76S。
    pub via_router: bool,
    /// R76S 上的 mihomo API 能访问。
    pub router_api_ok: bool,
    /// 本机 mihomo 的 TUN 开关；None 表示本机没有可访问的 controller。
    pub local_tun: Option<bool>,
    pub foreign_ok: bool,
    pub domestic_ok: bool,
    /// 访问国外 IP 服务看到的出口。
    pub egress_foreign: Option<String>,
    /// 访问国内 IP 服务看到的出口（家宽 / 当前网络的真实 IP）。
    pub egress_domestic: Option<String>,
    /// 全局模式下国内 IP 服务也走代理，两个出口必然相同，不能据此判断直连。
    pub global_mode: bool,
}

impl Snapshot {
    /// 国外出口 == 国内出口：说明国外流量其实走了直连。
    fn egress_is_direct(&self) -> bool {
        !self.global_mode
            && matches!((&self.egress_foreign, &self.egress_domestic), (Some(a), Some(b)) if a == b)
    }
}

pub fn classify(s: &Snapshot, labels: &Labels, group: &str) -> Status {
    use Code::*;
    let mk = |color, code, tpl: &str| Status { color, code, text: tpl.replace("{group}", group) };

    if let Some(e) = &s.error {
        return Status { color: Color::Gray, code: CheckError, text: format!("{} · {}", labels.check_error, e) };
    }

    if s.via_router {
        if !s.router_api_ok {
            return mk(Color::Gray, RouterUnreachable, &labels.router_unreachable);
        }
        return match (s.foreign_ok, s.domestic_ok) {
            (true, _) if s.egress_is_direct() => mk(Color::Red, RouterDirect, &labels.router_direct),
            (true, _) => mk(Color::Green, OkRouter, &labels.ok_router),
            (false, true) => mk(Color::Yellow, ProxyDown, &labels.proxy_down),
            (false, false) => mk(Color::Red, RouterDirect, &labels.router_direct),
        };
    }

    if s.local_tun == Some(true) {
        return match s.foreign_ok {
            true if s.egress_is_direct() => mk(Color::Red, TunDirect, &labels.tun_direct),
            true => mk(Color::Blue, BackupTun, &labels.backup_tun),
            false => mk(Color::Yellow, ProxyDown, &labels.proxy_down),
        };
    }

    if !s.foreign_ok && !s.domestic_ok {
        return mk(Color::Gray, Offline, "网络不通");
    }
    mk(Color::Red, NotViaRouter, &labels.not_via_router)
}

pub fn stale(labels: &Labels, secs: u64) -> Status {
    Status { color: Color::Gray, code: Code::CheckError, text: labels.stale.replace("{secs}", &secs.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Snapshot {
        Snapshot {
            foreign_ok: true,
            domestic_ok: true,
            egress_foreign: Some("203.0.113.43".into()),
            egress_domestic: Some("198.51.100.3".into()),
            ..Default::default()
        }
    }

    fn run(s: Snapshot) -> Status {
        classify(&s, &Labels::default(), "电脑组")
    }

    #[test]
    fn cases() {
        let router = |f: fn(&mut Snapshot)| {
            let mut s = Snapshot { via_router: true, router_api_ok: true, ..base() };
            f(&mut s);
            s
        };
        let tun = |f: fn(&mut Snapshot)| {
            let mut s = Snapshot { local_tun: Some(true), ..base() };
            f(&mut s);
            s
        };
        let table: Vec<(&str, Snapshot, Color, Code)> = vec![
            ("经 R76S 正常", router(|_| {}), Color::Green, Code::OkRouter),
            ("经 R76S 但出口是直连", router(|s| s.egress_foreign = s.egress_domestic.clone()), Color::Red, Code::RouterDirect),
            ("经 R76S 全不通", router(|s| { s.foreign_ok = false; s.domestic_ok = false }), Color::Red, Code::RouterDirect),
            ("经 R76S 代理不通", router(|s| s.foreign_ok = false), Color::Yellow, Code::ProxyDown),
            ("经 R76S API 不通", router(|s| s.router_api_ok = false), Color::Gray, Code::RouterUnreachable),
            ("备用 TUN 正常", tun(|_| {}), Color::Blue, Code::BackupTun),
            ("备用 TUN 代理不通", tun(|s| s.foreign_ok = false), Color::Yellow, Code::ProxyDown),
            ("备用 TUN 但出口直连", tun(|s| s.egress_foreign = s.egress_domestic.clone()), Color::Red, Code::TunDirect),
            ("没经 R76S 没开 TUN", base(), Color::Red, Code::NotViaRouter),
            ("本机 controller 不可达也算没开 TUN", Snapshot { local_tun: None, ..base() }, Color::Red, Code::NotViaRouter),
            ("TUN 关着", Snapshot { local_tun: Some(false), ..base() }, Color::Red, Code::NotViaRouter),
            ("完全断网", Snapshot { foreign_ok: false, domestic_ok: false, ..base() }, Color::Gray, Code::Offline),
            ("检测出错", Snapshot { error: Some("boom".into()), ..router(|_| {}) }, Color::Gray, Code::CheckError),
        ];
        for (name, s, color, code) in table {
            let st = run(s);
            assert_eq!((st.color, st.code), (color, code), "{name}");
        }
    }

    #[test]
    fn group_placeholder() {
        let s = Snapshot { via_router: true, router_api_ok: true, ..base() };
        assert_eq!(run(s).text, "电脑组 · 代理正常");
    }

    #[test]
    fn global_mode_same_egress_is_not_direct() {
        let mut s = Snapshot { local_tun: Some(true), global_mode: true, ..base() };
        s.egress_foreign = s.egress_domestic.clone();
        assert_eq!(run(s).color, Color::Blue);
    }

    #[test]
    fn unknown_egress_is_not_direct() {
        let s = Snapshot { via_router: true, router_api_ok: true, egress_domestic: None, ..base() };
        assert_eq!(run(s).color, Color::Green);
    }

    #[test]
    fn stale_text() {
        assert_eq!(stale(&Labels::default(), 45).text, "超过 45 秒没有新结果");
    }
}
