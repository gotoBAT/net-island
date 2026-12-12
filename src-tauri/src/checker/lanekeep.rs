//! OpenWrt LaneKeep (ubus JSON-RPC) 只读客户端。
//! 通过 `/ubus` 读取 `lanekeep.status` 与 `lanekeep.nodes`，映射为 NetIsland 所需的组/节点/模式信息。

use crate::config::Controller;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const SESSION_TTL: Duration = Duration::from_secs(240);
const RPC_TIMEOUT: Duration = Duration::from_secs(4);
const ZERO_SID: &str = "00000000000000000000000000000000";

#[derive(Debug, Clone)]
pub struct Session {
    endpoint: String,
    user: String,
    pass: String,
    sid: String,
    at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub controller: String,
    pub version: String,
    pub group: String,
    pub mode: Option<String>,
    pub chain: Vec<String>,
}

pub fn is_lanekeep(c: &Controller) -> bool {
    c.kind.eq_ignore_ascii_case("lanekeep")
}

pub fn normalize_base(addr: &str, router_ip: &str) -> Option<String> {
    let raw = addr.trim();
    let s = if raw.is_empty() { router_ip.trim() } else { raw };
    if s.is_empty() {
        return None;
    }
    let with_scheme = if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else {
        format!("http://{s}")
    };
    let trimmed = with_scheme.trim_end_matches('/');
    let base = trimmed.strip_suffix("/ubus").unwrap_or(trimmed).trim_end_matches('/');
    (!base.is_empty()).then(|| base.to_string())
}

pub fn parse_credentials(secret: &str) -> (String, String) {
    if let Some((u, p)) = secret.split_once(':') {
        let user = if u.trim().is_empty() { "root" } else { u.trim() };
        (user.to_string(), p.to_string())
    } else {
        ("root".to_string(), secret.to_string())
    }
}

pub async fn fetch(
    http: &reqwest::Client,
    cache: &mut Option<Session>,
    ctrl: &Controller,
    router_ip: &str,
    local_ip: Option<&str>,
) -> Result<Info> {
    let base = normalize_base(&ctrl.address, router_ip).ok_or_else(|| anyhow!("未配置 LaneKeep 地址"))?;
    let endpoint = format!("{base}/ubus");
    let (user, pass) = parse_credentials(&ctrl.secret);

    let status = call_with_session(http, cache, &endpoint, &user, &pass, "lanekeep", "status").await?;
    let nodes = call_with_session(http, cache, &endpoint, &user, &pass, "lanekeep", "nodes").await.ok();

    parse_info(&base, &status, nodes.as_ref(), local_ip)
}

async fn call_with_session(
    http: &reqwest::Client,
    cache: &mut Option<Session>,
    endpoint: &str,
    user: &str,
    pass: &str,
    object: &str,
    method: &str,
) -> Result<Value> {
    let sid = ensure_session(http, cache, endpoint, user, pass).await?;
    match ubus_call(http, endpoint, &sid, object, method, json!({})).await {
        Ok((0, data)) => Ok(data),
        // ubus code 6 = UBUS_STATUS_PERMISSION_DENIED（会话过期时重登一次）
        Ok((6, _)) => {
            *cache = None;
            let sid = ensure_session(http, cache, endpoint, user, pass).await?;
            let (code, data) = ubus_call(http, endpoint, &sid, object, method, json!({})).await?;
            if code != 0 {
                bail!("ubus {object}.{method} 返回错误码 {code}");
            }
            Ok(data)
        }
        Ok((code, _)) => bail!("ubus {object}.{method} 返回错误码 {code}"),
        Err(e) => Err(e),
    }
}

async fn ensure_session(
    http: &reqwest::Client,
    cache: &mut Option<Session>,
    endpoint: &str,
    user: &str,
    pass: &str,
) -> Result<String> {
    if let Some(s) = cache.as_ref() {
        if s.endpoint == endpoint && s.user == user && s.pass == pass && s.at.elapsed() < SESSION_TTL {
            return Ok(s.sid.clone());
        }
    }
    let (code, data) = ubus_call(
        http,
        endpoint,
        ZERO_SID,
        "session",
        "login",
        json!({ "username": user, "password": pass }),
    )
    .await?;
    if code != 0 {
        bail!("ubus 登录失败（错误码 {code}）");
    }
    let sid = data["ubus_rpc_session"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("ubus 登录响应缺少 session"))?
        .to_string();
    *cache = Some(Session {
        endpoint: endpoint.to_string(),
        user: user.to_string(),
        pass: pass.to_string(),
        sid: sid.clone(),
        at: Instant::now(),
    });
    Ok(sid)
}

async fn ubus_call(
    http: &reqwest::Client,
    endpoint: &str,
    sid: &str,
    object: &str,
    method: &str,
    args: Value,
) -> Result<(i64, Value)> {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "call",
        "params": [sid, object, method, args],
    });
    let resp = http
        .post(endpoint)
        .timeout(RPC_TIMEOUT)
        .json(&payload)
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("ubus HTTP {}", resp.status());
    }
    let v: Value = resp.json().await?;
    if let Some(err) = v.get("error") {
        bail!("ubus RPC 错误: {err}");
    }
    let arr = v["result"].as_array().ok_or_else(|| anyhow!("ubus 响应缺少 result"))?;
    let code = arr.first().and_then(|x| x.as_i64()).ok_or_else(|| anyhow!("ubus 状态码无效"))?;
    let data = arr.get(1).cloned().unwrap_or(Value::Null);
    Ok((code, data))
}

pub fn parse_info(base: &str, status: &Value, nodes: Option<&Value>, local_ip: Option<&str>) -> Result<Info> {
    if status["ok"].as_bool() != Some(true) {
        bail!("lanekeep.status 返回 ok != true");
    }

    let core_running = status["core"]["running"].as_bool().unwrap_or(false);
    let gate_state = status["gate"]["state"].as_str().unwrap_or("");
    let current_ver = status["current_version"].as_str().unwrap_or("");

    let version = if !core_running {
        "LaneKeep (核心未运行)".to_string()
    } else if !gate_state.is_empty() && gate_state != "OPEN" {
        format!("LaneKeep (门控 {gate_state})")
    } else if !current_ver.is_empty() {
        current_ver.to_string()
    } else {
        "LaneKeep".to_string()
    };

    let group_key = resolve_group(status, local_ip);
    let group_label = group_zh(&group_key);

    let mode = match group_key.as_str() {
        "global" => Some("global".to_string()),
        "direct" => Some("direct".to_string()),
        _ => Some("rule".to_string()),
    };

    let mut chain = vec![group_label.clone()];
    if group_key != "direct" {
        if let Some(node_name) = resolve_node_name(status, nodes, &group_key) {
            chain.push(node_name);
        }
    }

    Ok(Info {
        controller: format!("lanekeep:{base}"),
        version,
        group: group_label,
        mode,
        chain,
    })
}

fn resolve_group(status: &Value, local_ip: Option<&str>) -> String {
    if let Some(ip) = local_ip {
        if let Some(members) = status["config"]["members"].as_object() {
            for key in ["global", "enhanced", "standard", "ondemand", "direct"] {
                if members
                    .get(key)
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().any(|x| x.as_str() == Some(ip)))
                    .unwrap_or(false)
                {
                    return key.to_string();
                }
            }
            for (key, val) in members {
                if val
                    .as_array()
                    .map(|arr| arr.iter().any(|x| x.as_str() == Some(ip)))
                    .unwrap_or(false)
                {
                    return key.clone();
                }
            }
        }
        if let Some(statics) = status["devices"]["static"].as_array() {
            if let Some(g) = statics
                .iter()
                .find(|d| d["ip"].as_str() == Some(ip))
                .and_then(|d| d["group"].as_str())
                .filter(|s| !s.is_empty())
            {
                return g.to_string();
            }
        }
    }
    status["config"]["unassigned"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("direct")
        .to_string()
}

fn resolve_node_name(status: &Value, nodes: Option<&Value>, group_key: &str) -> Option<String> {
    let group_node = status["config"]["group_nodes"][group_key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let fallback_node = status["config"]["fallbacks"][group_key]["node"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let default_node = nodes
        .and_then(|n| n["default_node"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let node_id = group_node.or(fallback_node).or(default_node)?;

    if let Some(list) = nodes.and_then(|n| n["nodes"].as_array()) {
        if let Some(name) = list
            .iter()
            .find(|item| item["id"].as_str() == Some(node_id))
            .and_then(|item| item["name"].as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(name.to_string());
        }
    }
    Some(node_id.to_string())
}

fn group_zh(key: &str) -> String {
    match key {
        "enhanced" => "增强组",
        "global" => "全局组",
        "standard" => "标准组",
        "ondemand" => "按需组",
        "direct" => "直连组",
        other => other,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_url() {
        assert_eq!(normalize_base("", "192.0.2.1").as_deref(), Some("http://192.0.2.1"));
        assert_eq!(normalize_base("192.0.2.1/", "").as_deref(), Some("http://192.0.2.1"));
        assert_eq!(normalize_base("http://192.0.2.1/ubus/", "").as_deref(), Some("http://192.0.2.1"));
    }

    #[test]
    fn parses_credentials() {
        assert_eq!(parse_credentials("secret"), ("root".into(), "secret".into()));
        assert_eq!(parse_credentials("admin:pass:123"), ("admin".into(), "pass:123".into()));
        assert_eq!(parse_credentials(":pass"), ("root".into(), "pass".into()));
    }

    #[test]
    fn maps_member_and_default_node() {
        let status = json!({
            "ok": true,
            "core": { "running": true },
            "gate": { "state": "OPEN" },
            "current_version": "lanekeep-test",
            "config": {
                "members": {
                    "enhanced": ["192.0.2.20"],
                    "global": ["192.0.2.30"]
                },
                "group_nodes": { "enhanced": "", "global": "node_2" },
                "fallbacks": { "enhanced": { "action": "proxy", "node": "" } },
                "unassigned": "direct"
            }
        });
        let nodes = json!({
            "ok": true,
            "default_node": "node_1",
            "nodes": [
                { "id": "node_1", "name": "node-us-1" },
                { "id": "node_2", "name": "node-jp-1" }
            ]
        });

        let info = parse_info("http://192.0.2.1", &status, Some(&nodes), Some("192.0.2.20")).unwrap();
        assert_eq!(info.group, "增强组");
        assert_eq!(info.mode.as_deref(), Some("rule"));
        assert_eq!(info.chain, vec!["增强组", "node-us-1"]);
        assert_eq!(info.controller, "lanekeep:http://192.0.2.1");
        assert_eq!(info.version, "lanekeep-test");

        let global = parse_info("http://192.0.2.1", &status, Some(&nodes), Some("192.0.2.30")).unwrap();
        assert_eq!(global.group, "全局组");
        assert_eq!(global.mode.as_deref(), Some("global"));
        assert_eq!(global.chain, vec!["全局组", "node-jp-1"]);

        let unassigned = parse_info("http://192.0.2.1", &status, Some(&nodes), Some("192.0.2.99")).unwrap();
        assert_eq!(unassigned.group, "直连组");
        assert_eq!(unassigned.mode.as_deref(), Some("direct"));
        assert_eq!(unassigned.chain, vec!["直连组"]);
    }
}
