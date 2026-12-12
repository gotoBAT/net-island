//! 定时检测引擎：每轮收集网关、controller、探测、出口信息，
//! 交给 state::classify 得到状态，再通过事件推给前端。

pub mod discover;
pub mod lanekeep;
pub mod mihomo;
pub mod probe;

use crate::config::Config;
use crate::state::{self, Color, Snapshot, Status};
use mihomo::{Client, Proxy};
use probe::Egress;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, Notify};

const HISTORY: usize = 30;
const CHANGES: usize = 6;

#[derive(Debug, Clone, Serialize)]
pub struct GroupView {
    pub name: String,
    pub kind: String,
    pub now: String,
    pub options: Vec<OptionView>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Tick {
    pub color: Color,
    pub ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub ts: u64,
    pub color: Color,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptionView {
    pub name: String,
    /// 选项本身是组时，组内节点数。
    pub count: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub status: Status,
    pub ts: u64,
    pub source: &'static str,
    pub controller: Option<String>,
    pub core_version: Option<String>,
    pub gateway: Option<String>,
    pub via_router: bool,
    pub local_tun: Option<bool>,
    pub foreign_ok: bool,
    pub foreign_ms: Option<u64>,
    pub domestic_ok: bool,
    pub egress: Option<Egress>,
    pub egress_age_secs: Option<u64>,
    pub domestic_ip: Option<String>,
    pub mode: Option<String>,
    pub router_api_ok: bool,
    pub chain: Vec<String>,
    /// 链路上的策略组（从入口往下），用于切换节点。
    pub groups: Vec<GroupView>,
    pub history: Vec<Tick>,
    pub changes: Vec<Change>,
    /// 这一轮状态颜色和上一轮不同（首轮为 false）。
    pub changed: bool,
    pub rounds_ok: u64,
    pub rounds_fail: u64,
    pub panel_url: String,
    pub stale_secs: u64,
    pub stale_text: String,
    pub interval_secs: u64,
}

struct EgressCache {
    foreign: Option<Egress>,
    domestic: Option<String>,
    at: Instant,
    /// 取出口时的链路终点，节点变了就重取。
    key: String,
}

pub struct Engine {
    pub config: Mutex<Config>,
    pub wake: Notify,
    force_egress: Mutex<bool>,
    egress: Mutex<Option<EgressCache>>,
    history: Mutex<VecDeque<Tick>>,
    changes: Mutex<VecDeque<Change>>,
    counters: Mutex<(u64, u64)>,
    lanekeep_session: Mutex<Option<lanekeep::Session>>,
    pub last: Mutex<Option<Report>>,
    http: reqwest::Client,
}

impl Engine {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self {
            config: Mutex::new(config),
            wake: Notify::new(),
            force_egress: Mutex::new(false),
            egress: Mutex::new(None),
            history: Mutex::new(VecDeque::new()),
            changes: Mutex::new(VecDeque::new()),
            counters: Mutex::new((0, 0)),
            lanekeep_session: Mutex::new(None),
            last: Mutex::new(None),
            http: probe::http(),
        })
    }

    pub async fn request_egress(&self) {
        *self.force_egress.lock().await = true;
        self.wake.notify_one();
    }

    /// 当前该用哪个 mihomo controller（经 R76S 用路由器的，否则用本机的）。
    pub async fn active_client(&self) -> Option<Client> {
        let cfg = self.config.lock().await.clone();
        let via_router = cfg.router_configured() && gateway_ip().as_deref() == Some(cfg.router_ip.trim());
        if via_router {
            if lanekeep::is_lanekeep(&cfg.router_controller) {
                return None;
            }
            discover::candidates(&cfg.router_controller).into_iter().next()
        } else {
            first_alive(discover::candidates(&cfg.local_controller)).await.map(|(c, _)| c)
        }
    }

    pub async fn run_once(&self) -> Report {
        let cfg = self.config.lock().await.clone();
        let gw_info = gateway_info();
        let gateway = gw_info.as_ref().map(|g| g.gateway.clone());
        let local_ip = gw_info.as_ref().and_then(|g| g.local_ip.clone());
        let via_router = cfg.router_configured() && gateway.as_deref() == Some(cfg.router_ip.trim());
        let use_lanekeep = via_router && lanekeep::is_lanekeep(&cfg.router_controller);

        // 1. controller
        let (client, controller_desc, core_version, router_api_ok, lk_info) = if use_lanekeep {
            let mut sess = self.lanekeep_session.lock().await;
            match lanekeep::fetch(&self.http, &mut sess, &cfg.router_controller, &cfg.router_ip, local_ip.as_deref()).await {
                Ok(info) => (None, Some(info.controller.clone()), Some(info.version.clone()), true, Some(info)),
                Err(_) => (None, None, None, false, None),
            }
        } else if via_router {
            let c = discover::candidates(&cfg.router_controller).into_iter().next();
            let v = match &c {
                Some(c) => c.version().await.ok(),
                None => None,
            };
            let ok = v.is_some();
            let c = c.filter(|_| ok);
            let desc = c.as_ref().map(|x| x.describe());
            (c, desc, v, ok, None)
        } else {
            match first_alive(discover::candidates(&cfg.local_controller)).await {
                Some((c, v)) => {
                    let desc = Some(c.describe());
                    (Some(c), desc, Some(v), false, None)
                }
                None => (None, None, None, false, None),
            }
        };
        let configs = match &client {
            Some(c) => c.configs().await.ok(),
            None => None,
        };
        let local_tun = if via_router { None } else { configs.as_ref().map(|c| c.0) };
        let mode = if let Some(info) = &lk_info {
            info.mode.clone()
        } else {
            configs.as_ref().map(|c| c.1.clone()).filter(|m| !m.is_empty())
        };
        let global_mode = mode.as_deref() == Some("global");

        // 2. 探测（并发）
        let (foreign_ms, domestic_ms) = tokio::join!(
            probe::reach(&self.http, &cfg.foreign_probe, Duration::from_secs(5)),
            probe::reach(&self.http, &cfg.domestic_probe, Duration::from_secs(3)),
        );
        let foreign_ok = foreign_ms.is_some();
        let domestic_ok = domestic_ms.is_some();

        // 3. 链路
        let (entry, chain, groups) = if let Some(info) = &lk_info {
            (Some(info.group.clone()), info.chain.clone(), vec![])
        } else {
            let proxies = match &client {
                Some(c) => c.proxies().await.ok(),
                None => None,
            };
            let entry = proxies.as_ref().and_then(|p| {
                if !cfg.entry_group.is_empty() && p.contains_key(&cfg.entry_group) {
                    Some(cfg.entry_group.clone())
                } else {
                    mihomo::guess_entry(p)
                }
            });
            let chain = match (&proxies, &entry) {
                (Some(p), Some(e)) => mihomo::resolve_chain(p, e),
                _ => vec![],
            };
            let groups = proxies.as_ref().map(|p| group_views(p, &chain)).unwrap_or_default();
            (entry, chain, groups)
        };

        // 4. 出口（有缓存）
        let source = if via_router { "router" } else if client.is_some() { "local" } else { "none" };
        let key = format!("{source}|{}|{}", gateway.clone().unwrap_or_default(), chain.last().cloned().unwrap_or_default());
        let (egress, egress_domestic, egress_age) = self.egress_info(&cfg, &key, foreign_ok, domestic_ok).await;

        // 5. 判定
        let snap = Snapshot {
            error: None,
            via_router,
            router_api_ok,
            local_tun,
            foreign_ok,
            domestic_ok,
            egress_foreign: egress.as_ref().map(|e| e.ip.clone()),
            egress_domestic: egress_domestic.clone(),
            global_mode,
        };
        let group_label = if !cfg.group_label.is_empty() {
            cfg.group_label.clone()
        } else {
            entry.clone().unwrap_or_else(|| "代理".into())
        };
        let status = state::classify(&snap, &cfg.labels, &group_label);

        let ts = now_ms();
        let (history, changed) = {
            let mut h = self.history.lock().await;
            let changed = h.back().map(|t| t.color != status.color).unwrap_or(false);
            h.push_back(Tick { color: status.color, ms: foreign_ms });
            while h.len() > HISTORY {
                h.pop_front();
            }
            (h.iter().copied().collect(), changed)
        };
        let changes = {
            let mut c = self.changes.lock().await;
            if changed || c.is_empty() {
                c.push_front(Change { ts, color: status.color, text: status.text.clone() });
                c.truncate(CHANGES);
            }
            c.iter().cloned().collect()
        };
        let (rounds_ok, rounds_fail) = {
            let mut c = self.counters.lock().await;
            if foreign_ok { c.0 += 1 } else { c.1 += 1 }
            *c
        };

        let report = Report {
            status,
            ts,
            source,
            controller: controller_desc,
            core_version,
            gateway,
            via_router,
            local_tun,
            foreign_ok,
            foreign_ms,
            domestic_ok,
            egress,
            egress_age_secs: egress_age,
            domestic_ip: egress_domestic,
            mode,
            router_api_ok,
            chain,
            groups,
            history,
            changes,
            changed,
            rounds_ok,
            rounds_fail,
            panel_url: cfg.panel_url.clone(),
            stale_secs: cfg.stale_secs,
            stale_text: state::stale(&cfg.labels, cfg.stale_secs).text,
            interval_secs: cfg.interval_secs,
        };
        *self.last.lock().await = Some(report.clone());
        report
    }

    async fn egress_info(
        &self,
        cfg: &Config,
        key: &str,
        foreign_ok: bool,
        domestic_ok: bool,
    ) -> (Option<Egress>, Option<String>, Option<u64>) {
        let forced = std::mem::take(&mut *self.force_egress.lock().await);
        let mut cache = self.egress.lock().await;
        let fresh = cache
            .as_ref()
            .map(|c| {
                c.key == key
                    && c.at.elapsed() < Duration::from_secs(cfg.egress_refresh_secs)
                    // 上次没查到、这次网络又通了，就立刻重查，不等 5 分钟。
                    && !(foreign_ok && c.foreign.is_none())
                    && !(domestic_ok && c.domestic.is_none())
            })
            .unwrap_or(false);
        if forced || !fresh {
            let (f, d) = tokio::join!(
                async { if foreign_ok { probe::foreign_egress(&self.http).await } else { None } },
                async { if domestic_ok { probe::domestic_egress(&self.http).await } else { None } },
            );
            *cache = Some(EgressCache { foreign: f, domestic: d, at: Instant::now(), key: key.to_string() });
        }
        let c = cache.as_ref().unwrap();
        (c.foreign.clone(), c.domestic.clone(), Some(c.at.elapsed().as_secs()))
    }
}

async fn first_alive(cands: Vec<Client>) -> Option<(Client, String)> {
    for c in cands {
        if let Ok(v) = c.version().await {
            return Some((c, v));
        }
    }
    None
}

fn is_virtual_iface(n: &str) -> bool {
    let n = n.to_ascii_lowercase();
    [
        "utun", "tun", "tap", "wintun", "meta", "mihomo", "clash", "singbox", "sing-box",
        "wg", "wireguard", "tailscale", "zerotier", "ppp", "ipsec",
        "vmware", "virtualbox", "hyper-v", "vethernet",
    ]
    .iter()
    .any(|p| n.contains(p))
}

fn is_fake_gateway(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified() || ip.is_loopback() || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
}

#[derive(Debug, Clone)]
pub struct GatewayInfo {
    pub gateway: String,
    pub local_ip: Option<String>,
}

pub fn gateway_ip() -> Option<String> {
    gateway_info().map(|g| g.gateway)
}

/// 物理网卡的网关与本机 IP。TUN 开着时“默认网卡”可能是 utun/Mihomo，所以要跳过虚拟网卡。
#[cfg(windows)]
pub fn gateway_info() -> Option<GatewayInfo> {
    use std::net::Ipv4Addr;
    use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    // netdev 0.36 在 Windows 上遇到 MAC 长度为 0 的 TUN 网卡（如 Mihomo/Wintun）会直接 panic，
    // 这里直接调 Win32 GetAdaptersAddresses 并跳过虚拟/隧道网卡。
    const IF_TYPE_PPP: u32 = 23;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_PROP_VIRTUAL: u32 = 53;
    const IF_TYPE_TUNNEL: u32 = 131;

    let mut len: u32 = 0;
    let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, None, &mut len) };
    if r != ERROR_BUFFER_OVERFLOW.0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(head), &mut len) };
    if r != ERROR_SUCCESS.0 {
        return None;
    }

    let mut best: Option<(u32, GatewayInfo)> = None;
    let mut cur = head;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        cur = a.Next;
        if a.OperStatus != IfOperStatusUp {
            continue;
        }
        if matches!(a.IfType, IF_TYPE_PPP | IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL) {
            continue;
        }
        let friendly = if a.FriendlyName.is_null() {
            String::new()
        } else {
            unsafe { a.FriendlyName.to_string().unwrap_or_default() }
        };
        let desc = if a.Description.is_null() {
            String::new()
        } else {
            unsafe { a.Description.to_string().unwrap_or_default() }
        };
        if is_virtual_iface(&friendly) || is_virtual_iface(&desc) {
            continue;
        }
        let mut gw = a.FirstGatewayAddress;
        while !gw.is_null() {
            let g = unsafe { &*gw };
            gw = g.Next;
            let sa = g.Address.lpSockaddr;
            if sa.is_null() {
                continue;
            }
            if unsafe { (*sa).sa_family } == AF_INET {
                let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                let b = unsafe { sin.sin_addr.S_un.S_un_b };
                let ip = Ipv4Addr::new(b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                if !is_fake_gateway(ip) {
                    let metric = a.Ipv4Metric;
                    if best.as_ref().map(|(m, _)| metric < *m).unwrap_or(true) {
                        let mut local_ip = None;
                        let mut ua = a.FirstUnicastAddress;
                        while !ua.is_null() {
                            let u = unsafe { &*ua };
                            ua = u.Next;
                            let usa = u.Address.lpSockaddr;
                            if !usa.is_null() && unsafe { (*usa).sa_family } == AF_INET {
                                let usin = unsafe { &*(usa as *const SOCKADDR_IN) };
                                let ub = unsafe { usin.sin_addr.S_un.S_un_b };
                                let uip = Ipv4Addr::new(ub.s_b1, ub.s_b2, ub.s_b3, ub.s_b4);
                                if !uip.is_unspecified() && !uip.is_loopback() && !uip.is_link_local() {
                                    local_ip = Some(uip.to_string());
                                    break;
                                }
                            }
                        }
                        best = Some((metric, GatewayInfo { gateway: ip.to_string(), local_ip }));
                    }
                    break;
                }
            }
        }
    }
    best.map(|(_, info)| info)
}

/// 物理网卡的网关与本机 IP。TUN 开着时“默认网卡”可能是 utun，所以要跳过虚拟网卡。
#[cfg(not(windows))]
pub fn gateway_info() -> Option<GatewayInfo> {
    let mut ifs = netdev::get_interfaces();
    ifs.sort_by_key(|i| i.index);
    if let Ok(g) = netdev::get_default_gateway() {
        if let Some(ip) = g.ipv4.first() {
            if !is_fake_gateway(*ip) {
                let local_ip = ifs
                    .iter()
                    .find(|i| i.gateway.as_ref().map(|gw| gw.ipv4.contains(ip)).unwrap_or(false))
                    .and_then(|i| i.ipv4.first())
                    .map(|n| n.addr().to_string());
                return Some(GatewayInfo { gateway: ip.to_string(), local_ip });
            }
        }
    }
    ifs.iter()
        .filter(|i| i.is_up() && !is_virtual_iface(&i.name) && !is_virtual_iface(i.friendly_name.as_deref().unwrap_or("")))
        .find_map(|i| {
            let gw = i
                .gateway
                .as_ref()?
                .ipv4
                .first()
                .filter(|ip| !is_fake_gateway(**ip))?;
            let local_ip = i.ipv4.first().map(|n| n.addr().to_string());
            Some(GatewayInfo { gateway: gw.to_string(), local_ip })
        })
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 链路上每个可切换的策略组（Selector），保持从入口往下的顺序。
fn group_views(p: &HashMap<String, Proxy>, chain: &[String]) -> Vec<GroupView> {
    chain
        .iter()
        .filter_map(|name| {
            let g = p.get(name)?;
            if !g.is_selector() || g.all.is_empty() {
                return None;
            }
            Some(GroupView {
                name: name.clone(),
                kind: g.kind.clone(),
                now: g.now.clone().unwrap_or_default(),
                options: g
                    .all
                    .iter()
                    .map(|o| OptionView {
                        name: o.clone(),
                        count: p.get(o).filter(|x| x.is_group()).map(|x| x.all.len()),
                    })
                    .collect(),
            })
        })
        .collect()
}
