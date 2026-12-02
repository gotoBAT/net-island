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
    /// 国家名（ip-api 给中文，备用源给英文）
    pub country: String,
    pub country_code: String,
    /// 州 / 省，如“加州”
    pub region: String,
    /// 城市，如“洛杉矶”
    pub city: String,
}

/// 国外视角看到的出口（带地理位置）。
pub async fn foreign_egress(c: &reqwest::Client) -> Option<Egress> {
    // 首选 ip-api：直接给中文国家 / 州 / 城市名（免费版只有 http，每分钟 45 次，够用）。
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct IpApi {
        status: String,
        query: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        country_code: String,
        #[serde(default)]
        region_name: String,
        #[serde(default)]
        city: String,
    }
    let url = "http://ip-api.com/json/?lang=zh-CN&fields=status,query,country,countryCode,regionName,city";
    if let Ok(r) = c.get(url).send().await {
        if let Ok(v) = r.json::<IpApi>().await {
            if v.status == "success" {
                return Some(Egress {
                    ip: v.query,
                    country: v.country,
                    country_code: v.country_code,
                    region: v.region_name,
                    city: v.city,
                });
            }
        }
    }
    #[derive(Deserialize)]
    struct IpSb {
        ip: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        country_code: String,
        #[serde(default)]
        region: String,
        #[serde(default)]
        city: String,
    }
    if let Ok(r) = c.get("https://api.ip.sb/geoip").send().await {
        if let Ok(v) = r.json::<IpSb>().await {
            return Some(Egress { ip: v.ip, country: v.country, country_code: v.country_code, region: v.region, city: v.city });
        }
    }
    #[derive(Deserialize)]
    struct IpInfo {
        ip: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        region: String,
        #[serde(default)]
        city: String,
    }
    let v: IpInfo = c.get("https://ipinfo.io/json").send().await.ok()?.json().await.ok()?;
    Some(Egress { ip: v.ip, country: v.country.clone(), country_code: v.country, region: v.region, city: v.city })
}

/// 国内视角看到的出口（一般就是当前网络的真实公网 IPv4）。
pub async fn domestic_egress(c: &reqwest::Client) -> Option<String> {
    // 优先使用 IPv4 国内源，避免在双栈网络下 myip.ipip.net 返回 IPv6 导致解析不到 IPv4。
    for url in [
        "https://4.ipw.cn",
        "https://ddns.oray.com/checkip",
        "https://whois.pconline.com.cn/ipJson.jsp?json=true",
        "http://ip.3322.net",
        "https://myip.ipip.net",
    ] {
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
