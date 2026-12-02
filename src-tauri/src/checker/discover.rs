//! 找到本机的 mihomo controller（Clash Verge Rev 为主）。

use super::mihomo::{Client, Transport};
use crate::config::Controller;
use std::path::PathBuf;

/// 按配置构造 controller；kind 为 auto 时自动发现，返回候选列表（按优先级）。
pub fn candidates(c: &Controller) -> Vec<Client> {
    let explicit = |kind: &str, addr: &str| -> Option<Client> {
        let transport = match kind {
            "http" => Transport::Tcp(strip_scheme(addr)?),
            "unix" => Transport::Unix(addr.to_string()),
            "pipe" => Transport::Pipe(addr.to_string()),
            _ => return None,
        };
        Some(Client { transport, secret: c.secret.clone() })
    };
    if c.kind != "auto" {
        return explicit(&c.kind, &c.address).into_iter().collect();
    }

    let mut out = Vec::new();
    #[cfg(unix)]
    {
        let uid = unsafe { libc::getuid() };
        let mut socks = vec![
            PathBuf::from(format!("/var/run/clash-verge-service/users/{uid}/verge-mihomo.sock")),
            std::env::temp_dir().join("verge-mihomo.sock"),
            PathBuf::from("/tmp/verge/verge-mihomo.sock"),
        ];
        socks.dedup();
        for p in socks.into_iter().filter(|p| p.exists()) {
            out.push(Client { transport: Transport::Unix(p.to_string_lossy().into()), secret: String::new() });
        }
    }
    #[cfg(windows)]
    {
        for name in [r"\\.\pipe\verge-mihomo", r"\\.\pipe\verge-mihomo-service"] {
            out.push(Client { transport: Transport::Pipe(name.into()), secret: String::new() });
        }
    }
    // Clash Verge 自己的 config.yaml 里如果开了 HTTP controller，也加进来。
    if let Some((addr, secret)) = verge_http_controller() {
        if let Some(a) = strip_scheme(&addr) {
            out.push(Client { transport: Transport::Tcp(a), secret });
        }
    }
    out
}

fn strip_scheme(addr: &str) -> Option<String> {
    let a = addr.trim().trim_start_matches("http://").trim_end_matches('/');
    if a.is_empty() {
        return None;
    }
    // ":9090" 这种只写端口的写法
    Some(if a.starts_with(':') { format!("127.0.0.1{a}") } else { a.replace("0.0.0.0", "127.0.0.1") })
}

fn verge_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("io.github.clash-verge-rev.clash-verge-rev"))
}

fn verge_http_controller() -> Option<(String, String)> {
    let dir = verge_dir()?;
    for f in ["clash-verge.yaml", "config.yaml"] {
        let Ok(text) = std::fs::read_to_string(dir.join(f)) else { continue };
        let Ok(v) = serde_yaml::from_str::<serde_yaml::Value>(&text) else { continue };
        let addr = v.get("external-controller").and_then(|x| x.as_str()).unwrap_or("");
        if !addr.is_empty() {
            let secret = v.get("secret").and_then(|x| x.as_str()).unwrap_or("").to_string();
            return Some((addr.to_string(), secret));
        }
    }
    None
}
