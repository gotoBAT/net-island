//! 定时检测引擎：每轮收集网关、controller、探测、出口信息，
//! 交给 state::classify 得到状态，再通过事件推给前端。

pub mod discover;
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

const HISTORY: usize = 12;

#[derive(Debug, Clone, Serialize)]
pub struct GroupView {
    pub name: String,
    pub now: String,
    pub options: Vec<OptionView>,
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
    pub chain: Vec<String>,
    pub chips: Option<GroupView>,
    pub nodes: Option<GroupView>,
    pub history: Vec<Color>,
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
    history: Mutex<VecDeque<Color>>,
    counters: Mutex<(u64, u64)>,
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
            counters: Mutex::new((0, 0)),
            last: Mutex::new(None),
            http: probe::http(),
        })
    }

    pub async fn request_egress(&self) {
        *self.force_egress.lock().await = true;
        self.wake.notify_one();
    }

    /// 当前该用哪个 controller（经 R76S 用路由器的，否则用本机的）。
    pub async fn active_client(&self) -> Option<Client> {
        let cfg = self.config.lock().await.clone();
        let via_router = cfg.router_configured() && gateway_ip().as_deref() == Some(cfg.router_ip.trim());
        if via_router {
            discover::candidates(&cfg.router_controller).into_iter().next()
        } else {
            first_alive(discover::candidates(&cfg.local_controller)).await.map(|(c, _)| c)
        }
    }

    pub async fn run_once(&self) -> Report {
        let cfg = self.config.lock().await.clone();
        let gateway = gateway_ip();
        let via_router = cfg.router_configured() && gateway.as_deref() == Some(cfg.router_ip.trim());

        // 1. controller
        let (client, core_version, router_api_ok) = if via_router {
            let c = discover::candidates(&cfg.router_controller).into_iter().next();
            let v = match &c {
                Some(c) => c.version().await.ok(),
                None => None,
            };
            let ok = v.is_some();
            (c.filter(|_| ok), v, ok)
        } else {
            match first_alive(discover::candidates(&cfg.local_controller)).await {
                Some((c, v)) => (Some(c), Some(v), false),
                None => (None, None, false),
            }
        };
        let configs = match &client {
            Some(c) => c.configs().await.ok(),
            None => None,
        };
        let local_tun = if via_router { None } else { configs.as_ref().map(|c| c.0) };
        let global_mode = configs.as_ref().map(|c| c.1 == "global").unwrap_or(false);

        // 2. 探测（并发）
        let (foreign_ms, domestic_ms) = tokio::join!(
            probe::reach(&self.http, &cfg.foreign_probe, Duration::from_secs(5)),
            probe::reach(&self.http, &cfg.domestic_probe, Duration::from_secs(3)),
        );
        let foreign_ok = foreign_ms.is_some();
        let domestic_ok = domestic_ms.is_some();

        // 3. 链路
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
        let (chips, nodes) = proxies.as_ref().map(|p| group_views(p, &chain)).unwrap_or((None, None));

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

        let history = {
            let mut h = self.history.lock().await;
            h.push_back(status.color);
            while h.len() > HISTORY {
                h.pop_front();
            }
            h.iter().copied().collect()
        };
        let (rounds_ok, rounds_fail) = {
            let mut c = self.counters.lock().await;
            if foreign_ok { c.0 += 1 } else { c.1 += 1 }
            *c
        };

        let report = Report {
            status,
            ts: now_ms(),
            source,
            controller: client.as_ref().map(|c| c.describe()),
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
            chain,
            chips,
            nodes,
            history,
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

/// 物理网卡的网关。TUN 开着时“默认网卡”可能是 utun，所以要跳过虚拟网卡。
pub fn gateway_ip() -> Option<String> {
    if let Ok(g) = netdev::get_default_gateway() {
        if let Some(ip) = g.ipv4.first() {
            return Some(ip.to_string());
        }
    }
    let virt = |n: &str| {
        let n = n.to_ascii_lowercase();
        ["utun", "tun", "tap", "wintun", "meta", "mihomo", "clash", "singbox", "sing-box", "wg", "ppp", "ipsec"]
            .iter()
            .any(|p| n.starts_with(p))
    };
    let mut ifs = netdev::get_interfaces();
    ifs.sort_by_key(|i| i.index);
    ifs.iter()
        .filter(|i| i.is_up() && !virt(&i.name) && !virt(i.friendly_name.as_deref().unwrap_or("")))
        .find_map(|i| i.gateway.as_ref()?.ipv4.first().map(|ip| ip.to_string()))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// chips：链路里最后一个“选项大多是组”的 Selector（如“实测国家”）；
/// nodes：链路里最后一个“选项大多是节点”的 Selector（如“日本-实测”）。
fn group_views(p: &HashMap<String, Proxy>, chain: &[String]) -> (Option<GroupView>, Option<GroupView>) {
    let view = |name: &str| -> Option<GroupView> {
        let g = p.get(name)?;
        Some(GroupView {
            name: name.to_string(),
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
    };
    let mut chips = None;
    let mut nodes = None;
    for name in chain {
        let Some(g) = p.get(name) else { continue };
        if !g.is_selector() || g.all.is_empty() {
            continue;
        }
        let groups = g.all.iter().filter(|o| p.get(*o).map(|x| x.is_group()).unwrap_or(false)).count();
        if groups * 2 >= g.all.len() {
            chips = Some(name.clone());
        } else {
            nodes = Some(name.clone());
        }
    }
    (chips.and_then(|n| view(&n)), nodes.and_then(|n| view(&n)))
}

