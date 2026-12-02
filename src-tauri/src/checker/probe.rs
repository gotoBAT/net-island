//! 连通性探测和出口 IP 查询。全部不设代理，走系统路由（TUN / 软路由透明代理），
//! 这样测到的就是普通程序真实的走向。

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(6))
        .user_agent("NetIsland/0.1")
        .build()
        .expect("http client")
}

/// 返回 Some(耗时 ms) 表示通。
pub async fn reach(c: &reqwest::Client, url: &str, timeout: Duration) -> Option<u64> {
    let t = Instant::now();
    let r = c.get(url).timeout(timeout).send().await.ok()?;
    let s = r.status();
    (s.is_success() || s.is_redirection()).then(|| t.elapsed().as_millis() as u64)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Egress {
    pub ip: String,
    pub country: String,
    pub country_code: String,
    pub city: String,
}

/// 国外视角看到的出口（带地理位置）。
pub async fn foreign_egress(c: &reqwest::Client) -> Option<Egress> {
    #[derive(Deserialize)]
    struct IpSb {
        ip: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        country_code: String,
        #[serde(default)]
        city: String,
    }
    if let Ok(r) = c.get("https://api.ip.sb/geoip").send().await {
        if let Ok(v) = r.json::<IpSb>().await {
            return Some(Egress { ip: v.ip, country: v.country, country_code: v.country_code, city: v.city });
        }
    }
    #[derive(Deserialize)]
    struct IpInfo {
        ip: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        city: String,
    }
    let v: IpInfo = c.get("https://ipinfo.io/json").send().await.ok()?.json().await.ok()?;
    Some(Egress { ip: v.ip, country: v.country.clone(), country_code: v.country, city: v.city })
}

/// 国内视角看到的出口（一般就是当前网络的真实公网 IP）。
pub async fn domestic_egress(c: &reqwest::Client) -> Option<String> {
    for url in ["https://4.ipw.cn", "https://myip.ipip.net"] {
        if let Ok(r) = c.get(url).send().await {
            if let Ok(t) = r.text().await {
                if let Some(ip) = first_ipv4(&t) {
                    return Some(ip);
                }
            }
        }
    }
    None
}

fn first_ipv4(s: &str) -> Option<String> {
    s.split(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .find(|t| t.parse::<std::net::Ipv4Addr>().is_ok())
        .map(|t| t.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_ip() {
        assert_eq!(super::first_ipv4("当前 IP：198.51.100.3  来自于：中国").as_deref(), Some("198.51.100.3"));
        assert_eq!(super::first_ipv4("nope"), None);
    }
}
