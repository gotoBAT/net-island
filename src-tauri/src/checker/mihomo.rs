//! mihomo（Clash Meta）REST API 的极简客户端。
//! 同一份 HTTP/1.1 代码跑在 TCP / Unix socket / Windows 命名管道上，
//! 因为 Clash Verge 的服务模式默认只开本地 socket，不开 HTTP 端口。

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Debug, Clone)]
pub enum Transport {
    /// host:port
    Tcp(String),
    #[allow(dead_code)]
    Unix(String),
    #[allow(dead_code)]
    Pipe(String),
}

#[derive(Debug, Clone)]
pub struct Client {
    pub transport: Transport,
    pub secret: String,
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

const TIMEOUT: Duration = Duration::from_secs(4);

impl Client {
    pub fn describe(&self) -> String {
        match &self.transport {
            Transport::Tcp(a) => format!("http://{a}"),
            Transport::Unix(p) => format!("unix:{p}"),
            Transport::Pipe(p) => format!("pipe:{p}"),
        }
    }

    async fn connect(&self) -> Result<Box<dyn Stream>> {
        Ok(match &self.transport {
            Transport::Tcp(addr) => Box::new(tokio::net::TcpStream::connect(addr).await?),
            #[cfg(unix)]
            Transport::Unix(p) => Box::new(tokio::net::UnixStream::connect(p).await?),
            #[cfg(windows)]
            Transport::Pipe(p) => {
                // Windows 命名管道并发繁忙时会瞬间返回 ERROR_PIPE_BUSY (231)，短暂重试几次。
                const ERROR_PIPE_BUSY: i32 = 231;
                let mut attempts = 0;
                let pipe = loop {
                    match tokio::net::windows::named_pipe::ClientOptions::new().open(p) {
                        Ok(pipe) => break pipe,
                        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 5 => {
                            attempts += 1;
                            tokio::time::sleep(Duration::from_millis(30)).await;
                        }
                        Err(e) => return Err(e.into()),
                    }
                };
                Box::new(pipe)
            }
            #[allow(unreachable_patterns)]
            _ => bail!("此平台不支持该连接方式"),
        })
    }

    pub async fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Vec<u8>)> {
        self.request_timeout(method, path, body, TIMEOUT).await
    }

    pub async fn request_timeout(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>)> {
        tokio::time::timeout(timeout, self.do_request(method, path, body))
            .await
            .map_err(|_| anyhow!("controller 超时"))?
    }

    async fn do_request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Vec<u8>)> {
        let mut s = self.connect().await.with_context(|| format!("连不上 {}", self.describe()))?;
        let host = match &self.transport {
            Transport::Tcp(a) => a.as_str(),
            _ => "localhost",
        };
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json\r\n");
        if !self.secret.is_empty() {
            req += &format!("Authorization: Bearer {}\r\n", self.secret);
        }
        if body.is_some() {
            req += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", payload.len());
        }
        req += "\r\n";
        req += &payload;
        s.write_all(req.as_bytes()).await?;
        s.flush().await?;
        // Windows 命名管道在对端关闭时可能报 broken pipe 而不是干净的 EOF：已收到数据就当作结束。
        let mut raw = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            match s.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
                Err(_) if !raw.is_empty() => break,
                Err(e) => return Err(e.into()),
            }
        }
        parse_response(&raw)
    }

    pub async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let (code, body) = self.request("GET", path, None).await?;
        if code == 401 {
            bail!("controller secret 不对 (401)");
        }
        if !(200..300).contains(&code) {
            bail!("controller 返回 {code}");
        }
        Ok(serde_json::from_slice(&body)?)
    }

    pub async fn version(&self) -> Result<String> {
        let v: Value = self.get_json("/version").await?;
        Ok(v["version"].as_str().unwrap_or("?").to_string())
    }

    /// (TUN 是否开启, 代理模式 rule/global/direct)
    pub async fn configs(&self) -> Result<(bool, String)> {
        let v: Value = self.get_json("/configs").await?;
        Ok((v["tun"]["enable"].as_bool().unwrap_or(false), v["mode"].as_str().unwrap_or("").to_lowercase()))
    }

    pub async fn proxies(&self) -> Result<HashMap<String, Proxy>> {
        #[derive(Deserialize)]
        struct R {
            proxies: HashMap<String, Proxy>,
        }
        let r: R = self.get_json("/proxies").await?;
        Ok(r.proxies)
    }

    /// 切换 Selector 组的节点。只在用户点击时调用。
    pub async fn select(&self, group: &str, name: &str) -> Result<()> {
        let path = format!("/proxies/{}", urlencoding::encode(group));
        let (code, body) = self.request("PUT", &path, Some(&serde_json::json!({ "name": name }))).await?;
        if !(200..300).contains(&code) {
            bail!("切换失败 {code}: {}", String::from_utf8_lossy(&body));
        }
        Ok(())
    }

    /// 让 mihomo 对一个组里所有节点测延迟。只发测试请求，不改任何设置。
    pub async fn group_delay(&self, group: &str, url: &str, timeout_ms: u64) -> Result<HashMap<String, u64>> {
        let path = format!(
            "/group/{}/delay?url={}&timeout={timeout_ms}",
            urlencoding::encode(group),
            urlencoding::encode(url)
        );
        let (code, body) = self
            .request_timeout("GET", &path, None, Duration::from_millis(timeout_ms + 3000))
            .await?;
        if !(200..300).contains(&code) {
            bail!("测速失败 {code}: {}", String::from_utf8_lossy(&body));
        }
        Ok(serde_json::from_slice(&body)?)
    }

    /// 单个节点/组测延迟。
    pub async fn delay(&self, name: &str, url: &str, timeout_ms: u64) -> Result<u64> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={timeout_ms}",
            urlencoding::encode(name),
            urlencoding::encode(url)
        );
        let (code, body) = self
            .request_timeout("GET", &path, None, Duration::from_millis(timeout_ms + 2000))
            .await?;
        if !(200..300).contains(&code) {
            bail!("超时");
        }
        let v: Value = serde_json::from_slice(&body)?;
        v["delay"].as_u64().ok_or_else(|| anyhow!("超时"))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Proxy {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub all: Vec<String>,
}

impl Proxy {
    pub fn is_group(&self) -> bool {
        self.now.is_some() || !self.all.is_empty()
    }
    pub fn is_selector(&self) -> bool {
        self.kind == "Selector"
    }
}

fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("响应格式不对"))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let body = &raw[split + 4..];
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| anyhow!("响应状态行不对"))?;
    let chunked = head
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    Ok((status, if chunked { dechunk(body)? } else { body.to_vec() }))
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = b.windows(2).position(|w| w == b"\r\n").ok_or_else(|| anyhow!("chunk 格式不对"))?;
        let size_str = String::from_utf8_lossy(&b[..line_end]);
        let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("").trim(), 16)?;
        b = &b[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if b.len() < size {
            bail!("chunk 被截断");
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size..];
        if b.starts_with(b"\r\n") {
            b = &b[2..];
        }
    }
}

/// 从入口组沿着 `now` 一路走到最终节点。
pub fn resolve_chain(proxies: &HashMap<String, Proxy>, entry: &str) -> Vec<String> {
    let mut chain = vec![entry.to_string()];
    let mut cur = entry.to_string();
    for _ in 0..16 {
        match proxies.get(&cur).and_then(|p| p.now.clone()) {
            Some(next) if !next.is_empty() && !chain.contains(&next) => {
                chain.push(next.clone());
                cur = next;
            }
            _ => break,
        }
    }
    chain
}

/// 自动挑一个入口组：优先常见名字，其次 GLOBAL 以外第一个 Selector。
pub fn guess_entry(proxies: &HashMap<String, Proxy>) -> Option<String> {
    const COMMON: &[&str] = &[
        "电脑组", "节点选择", "🚀 节点选择", "PROXY", "Proxy", "PROXY-代理", "代理", "🚀 节点", "Select",
    ];
    for n in COMMON {
        if proxies.get(*n).map(|p| p.is_group()).unwrap_or(false) {
            return Some(n.to_string());
        }
    }
    let mut names: Vec<&String> = proxies
        .iter()
        .filter(|(k, p)| p.is_selector() && k.as_str() != "GLOBAL")
        .map(|(k, _)| k)
        .collect();
    names.sort();
    names.first().map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        let (c, b) = parse_response(raw).unwrap();
        assert_eq!(c, 200);
        assert_eq!(b, b"{\"a\":1}");
    }

    #[test]
    fn parses_plain() {
        let raw = b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(parse_response(raw).unwrap().0, 204);
    }

    #[test]
    fn chain_follows_now() {
        let mut m = HashMap::new();
        let g = |now: &str| Proxy { kind: "Selector".into(), now: Some(now.into()), all: vec![now.into()] };
        m.insert("机场".to_string(), g("实测国家"));
        m.insert("实测国家".to_string(), g("日本-实测"));
        m.insert("日本-实测".to_string(), g("大阪"));
        m.insert("大阪".to_string(), Proxy { kind: "Vless".into(), now: None, all: vec![] });
        assert_eq!(resolve_chain(&m, "机场"), vec!["机场", "实测国家", "日本-实测", "大阪"]);
    }
}
