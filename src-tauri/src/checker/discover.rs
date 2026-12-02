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
    let mut seen = std::collections::HashSet::new();
    let mut push = |transport: Transport, secret: String| {
        let key = format!("{transport:?}|{secret}");
        if seen.insert(key) {
            out.push(Client { transport, secret });
        }
    };
    let verge = verge_controllers();

    #[cfg(unix)]
    {
        let uid = unsafe { libc::getuid() };
        let mut socks = vec![
            PathBuf::from(format!("/var/run/clash-verge-service/users/{uid}/verge-mihomo.sock")),
            std::env::temp_dir().join("verge-mihomo.sock"),
            PathBuf::from("/tmp/verge/verge-mihomo.sock"),
        ];
        if let Some(u) = &verge.unix {
            socks.push(PathBuf::from(u));
        }
        socks.dedup();
        for p in socks.into_iter().filter(|p| p.exists()) {
            let s: String = p.to_string_lossy().into();
            push(Transport::Unix(s.clone()), String::new());
            if !verge.secret.is_empty() {
                push(Transport::Unix(s), verge.secret.clone());
            }
        }
    }
    #[cfg(windows)]
    {
        // Clash Verge Rev 新版使用带哈希的命名管道（如 verge-mihomo-production-<hash>），
        // 枚举 \\.\pipe\ 找到所有存活的 verge-mihomo* 管道，再补上配置里声明的和旧版固定名。
        let mut pipes = scan_verge_pipes();
        if let Some(p) = &verge.pipe {
            pipes.push(p.clone());
        }
        pipes.push(r"\\.\pipe\verge-mihomo".into());
        pipes.push(r"\\.\pipe\verge-mihomo-service".into());
        for name in pipes {
            push(Transport::Pipe(name.clone()), String::new());
            if !verge.secret.is_empty() {
                push(Transport::Pipe(name), verge.secret.clone());
            }
        }
    }
    // Clash Verge 自己的 config.yaml 里如果开了 HTTP controller，也加进来。
    if let Some(addr) = verge.http {
        if let Some(a) = strip_scheme(&addr) {
            push(Transport::Tcp(a), verge.secret);
        }
    }
    out
}

#[cfg(windows)]
fn scan_verge_pipes() -> Vec<String> {
    use windows::core::w;
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW};

    let mut found = Vec::new();
    let mut data = WIN32_FIND_DATAW::default();
    let Ok(handle) = (unsafe { FindFirstFileW(w!(r"\\.\pipe\*"), &mut data) }) else {
        return found;
    };
    loop {
        let end = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        let name = String::from_utf16_lossy(&data.cFileName[..end]);
        if name.to_ascii_lowercase().starts_with("verge-mihomo") {
            found.push(format!(r"\\.\pipe\{name}"));
        }
        if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
            break;
        }
    }
    let _ = unsafe { FindClose(handle) };
    found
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

#[derive(Default)]
struct VergeControllers {
    http: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pipe: Option<String>,
    #[cfg_attr(not(unix), allow(dead_code))]
    unix: Option<String>,
    secret: String,
}

fn verge_controllers() -> VergeControllers {
    let mut out = VergeControllers::default();
    let Some(dir) = verge_dir() else { return out };
    for f in ["clash-verge.yaml", "config.yaml"] {
        let Ok(text) = std::fs::read_to_string(dir.join(f)) else { continue };
        let Ok(v) = serde_yaml::from_str::<serde_yaml::Value>(&text) else { continue };
        if out.http.is_none() {
            if let Some(addr) = v.get("external-controller").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                out.http = Some(addr.to_string());
            }
        }
        if out.pipe.is_none() {
            if let Some(p) = v.get("external-controller-pipe").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                out.pipe = Some(p.to_string());
            }
        }
        if out.unix.is_none() {
            if let Some(u) = v.get("external-controller-unix").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                out.unix = Some(u.to_string());
            }
        }
        if out.secret.is_empty() {
            if let Some(s) = v.get("secret").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                out.secret = s.to_string();
            }
        }
    }
    out
}
