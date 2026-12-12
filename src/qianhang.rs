//! 千行远程品牌默认值 + 中继计费 broker（v1）。
//!
//! - 显示名「千行远程」；
//! - 新安装默认指向平台 hbbs/中继；
//! - 连接前 `relay.prepare`，直连成功 `relay.cancel`，走中继 `relay.activate`，
//!   断开 `relay.stop`；active 期间定期 `relay.status` 续预授权。
//!
//! v1 使用客户端上报时长（hbbr 原版）；v2 再接网关 `QHD1` 做服务端权威计量。
//! 配置项（由桌面宿主/安装器写入客户端配置）：
//!   qhd-remote-api        平台 API，默认构建期 QHD_API_SERVER
//!   qhd-remote-product    当前档位的开放商品 pa_ ID
//!   qhd-remote-key        用户 qhdok_ 密钥（自动开通/绑定）
//!   qhd-remote-max-minutes 单会话最大分钟数，默认 60

use std::time::{Duration, Instant};

use hbb_common::anyhow::{anyhow, bail, Result};
use hbb_common::config;
use serde_json::{json, Value};

const OPTION_API: &str = "qhd-remote-api";
const OPTION_PRODUCT: &str = "qhd-remote-product";
const OPTION_KEY: &str = "qhd-remote-key";
const OPTION_MAX_MINUTES: &str = "qhd-remote-max-minutes";

const DEFAULT_API: &str = match option_env!("QHD_API_SERVER") {
    Some(v) => v,
    None => "https://ai.qianhangdi.com",
};

pub const APP_NAME: &str = "千行远程";

fn set_default(key: &str, value: Option<String>) {
    let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) else {
        return;
    };
    config::DEFAULT_SETTINGS
        .write()
        .unwrap()
        .entry(key.to_owned())
        .or_insert(value);
}

/// 读取 exe 同目录的 `qianhang.json`（应用包 `client/` 里带一份）。
/// 字段：server / relay / key / api。这样客户端构建一次即可换环境，不需要重编。
fn qianhang_json() -> Option<Value> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join("qianhang.json");
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn json_str(cfg: &Option<Value>, key: &str) -> Option<String> {
    cfg.as_ref()
        .and_then(|v| v.get(key))
        .and_then(|v| v.as_str())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// 在 load_custom_client 之后调用：锁定品牌名，并补默认服务器。
///
/// 优先级：exe 同目录 `qianhang.json` → 构建期环境变量 → 保持 RustDesk 默认。
/// 默认值只写入 DEFAULT_SETTINGS（优先级低于用户已保存配置），
/// 不覆盖用户手动改过的服务器；后续版本可改为 OVERWRITE_SETTINGS 强制锁定。
pub fn apply_defaults() {
    *config::APP_NAME.write().unwrap() = APP_NAME.to_owned();
    // 千行远程是应用内便携分发的客户端，不提供 RustDesk 的系统安装/服务安装；
    // 隐藏主界面「未安装版本/UAC」横幅和安装入口，避免误导用户。
    config::HARD_SETTINGS
        .write()
        .unwrap()
        .entry("disable-installation".to_owned())
        .or_insert_with(|| "Y".to_owned());
    let cfg = qianhang_json();
    let server =
        json_str(&cfg, "server").or_else(|| option_env!("QHD_REMOTE_SERVER").map(str::to_owned));
    let relay =
        json_str(&cfg, "relay").or_else(|| option_env!("QHD_RELAY_SERVER").map(str::to_owned));
    let key = json_str(&cfg, "key").or_else(|| option_env!("QHD_REMOTE_KEY").map(str::to_owned));
    let api = json_str(&cfg, "api").or_else(|| option_env!("QHD_API_SERVER").map(str::to_owned));
    set_default("custom-rendezvous-server", server);
    set_default("relay-server", relay);
    set_default("key", key);
    set_default("api-server", api.clone());
    set_default(OPTION_API, api);
    // hbbs 1.1.16 不处理 UDP 上的 RegisterPk（只支持 TCP/WS），默认走 TCP 注册。
    set_default("disable-udp", Some("Y".to_owned()));
}

#[derive(Clone)]
struct BrokerConfig {
    api: String,
    product: String,
    key: String,
    max_minutes: u32,
}

/// 环境变量优先（桌面宿主拉起客户端时注入，密钥不落盘），其次读客户端配置。
fn env_or(option: &str, env_key: &str) -> String {
    if let Ok(v) = std::env::var(env_key) {
        let v = v.trim();
        if !v.is_empty() {
            return v.to_owned();
        }
    }
    config::Config::get_option(option).trim().to_owned()
}

fn broker_config() -> Option<BrokerConfig> {
    let mut api = env_or(OPTION_API, "QHD_REMOTE_API");
    if api.is_empty() {
        api = DEFAULT_API.to_owned();
    }
    let product = env_or(OPTION_PRODUCT, "QHD_REMOTE_PRODUCT");
    let key = env_or(OPTION_KEY, "QHD_REMOTE_API_KEY");
    if product.is_empty() || key.is_empty() {
        return None;
    }
    let max_minutes = env_or(OPTION_MAX_MINUTES, "QHD_REMOTE_MAX_MINUTES")
        .parse::<u32>()
        .unwrap_or(60)
        .clamp(1, 1440);
    Some(BrokerConfig {
        api,
        product,
        key,
        max_minutes,
    })
}

/// 是否配置了中继计费；未配置时保持现有直连/中继行为（开发/自建场景）。
pub fn broker_enabled() -> bool {
    broker_config().is_some()
}

/// 一次中继会话。prepare 成功后持有；直连成功 cancel，中继成功 activate 后计时。
#[derive(Clone)]
pub struct RelaySession {
    cfg: BrokerConfig,
    session_id: String,
    started: Option<Instant>,
}

impl RelaySession {
    /// 连接前准备：失败返回 Err（调用方决定是否阻止中继）。
    pub async fn prepare(peer_id: &str) -> Result<Option<Self>> {
        let Some(cfg) = broker_config() else {
            return Ok(None);
        };
        let out = mcp_call(
            &cfg,
            "relay.prepare",
            json!({ "peer_id": peer_id, "max_minutes": cfg.max_minutes }),
        )
        .await?;
        let session_id = out
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("relay.prepare 缺少 session_id"))?
            .to_owned();
        Ok(Some(Self {
            cfg,
            session_id,
            started: None,
        }))
    }

    pub fn mark_started(&mut self) {
        self.started = Some(Instant::now());
    }

    pub async fn activate(&self) -> Result<()> {
        mcp_call(
            &self.cfg,
            "relay.activate",
            json!({ "session_id": self.session_id }),
        )
        .await
        .map(|_| ())
    }

    /// active 期间续预授权；失败只记日志，不中断会话。
    pub async fn heartbeat(&self) -> Result<()> {
        mcp_call(
            &self.cfg,
            "relay.status",
            json!({ "session_id": self.session_id }),
        )
        .await
        .map(|_| ())
    }

    pub async fn cancel(self) -> Result<()> {
        mcp_call(
            &self.cfg,
            "relay.cancel",
            json!({ "session_id": self.session_id }),
        )
        .await
        .map(|_| ())
    }

    pub async fn stop(self) -> Result<()> {
        let duration_seconds = self.started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        mcp_call(
            &self.cfg,
            "relay.stop",
            json!({
                "session_id": self.session_id,
                "duration_seconds": duration_seconds,
            }),
        )
        .await
        .map(|_| ())
    }
}

async fn mcp_call(cfg: &BrokerConfig, name: &str, arguments: Value) -> Result<Value> {
    let url = format!(
        "{}/v1/mcp/{}",
        cfg.api.trim_end_matches('/'),
        cfg.product.trim()
    );
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()?;
    let resp = client
        .post(&url)
        .bearer_auth(&cfg.key)
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| anyhow!("MCP 响应不是 JSON（{}）：{}", status, e))?;
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        bail!("{} 失败：{}", name, msg);
    }
    let result = v
        .get("result")
        .ok_or_else(|| anyhow!("{} 缺少 result", name))?;
    if let Some(sc) = result.get("structuredContent") {
        if !sc.is_null() {
            return Ok(sc.clone());
        }
    }
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        if let Some(txt) = content
            .first()
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
        {
            return serde_json::from_str(txt).map_err(|e| anyhow!("MCP content 不是 JSON：{}", e));
        }
    }
    Ok(result.clone())
}
