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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use hbb_common::anyhow::{anyhow, bail, Result};
use hbb_common::config;
use hbb_common::log;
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
    // 账号登录/通讯录尚未对接平台（/api/login-options 未实现），
    // 隐藏客户端自带的登录/账号入口，避免用户点击后看到解析错误。
    config::HARD_SETTINGS
        .write()
        .unwrap()
        .entry("disable-account".to_owned())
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
    // 开源 hbbs 只通过 UDP 21116 管理在线注册（TCP 上 RegisterPk 返回 NOT_SUPPORT），
    // 保持上游默认的 UDP 注册，不要设置 disable-udp。
    start_device_heartbeat();
}

static DEVICE_HEARTBEAT_STARTED: AtomicBool = AtomicBool::new(false);
static ACCOUNT_NAME: RwLock<String> = RwLock::new(String::new());

/// 返回账号昵称（设备心跳响应写入；空串表示未登录或未绑定）。
pub fn account_name() -> String {
    ACCOUNT_NAME.read().unwrap().clone()
}

/// 已登录桌面端启动客户端时，宿主注入 QHD_REMOTE_DEVICE_TOKEN。
/// 后台每 60 秒上报 peer_id/名称/系统，把设备绑定到账号并刷新在线状态；
/// 独立启动（没有令牌）时什么都不做，不影响连接。
pub fn start_device_heartbeat() {
    if DEVICE_HEARTBEAT_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let token = std::env::var("QHD_REMOTE_DEVICE_TOKEN").unwrap_or_default();
    if token.trim().is_empty() {
        return;
    }
    let api = std::env::var("QHD_REMOTE_API")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            let v = config::Config::get_option("api-server").trim().to_owned();
            if v.is_empty() {
                DEFAULT_API.to_owned()
            } else {
                v
            }
        });
    let url = format!("{}/user/remote/device/register", api.trim_end_matches('/'));
    let header = format!("Authorization: Bearer {}", token.trim());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        loop {
            let id = config::Config::get_id();
            if !id.trim().is_empty() {
                let body = json!({
                    "peer_id": id,
                    "name": crate::common::hostname(),
                    "platform": std::env::consts::OS,
                    "version": client_version(),
                })
                .to_string();
                match crate::post_request_sync(url.clone(), body, &header) {
                    Ok(text) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&text) {
                            let name = v
                                .get("data")
                                .unwrap_or(&v)
                                .get("account")
                                .and_then(|a| a.get("nickname"))
                                .and_then(|n| n.as_str())
                                .unwrap_or("");
                            if !name.is_empty() {
                                *ACCOUNT_NAME.write().unwrap() = name.to_owned();
                            }
                        }
                    }
                    Err(e) => log::debug!("device heartbeat failed: {}", e),
                }
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

/// 设备列表展示的客户端版本：优先读 exe 同目录 `version.txt`（应用包发布版本）。
fn client_version() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("version.txt")))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::VERSION.to_owned())
}

#[derive(Clone)]
struct BrokerConfig {
    api: String,
    product: String,
    key: String,
    max_minutes: u32,
    /// 来源应用包 ID（pa_...）：让「我的消费」把中继订单归到千行远程应用。
    app_id: String,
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
    let app_id = std::env::var("QHD_REMOTE_APP_ID")
        .unwrap_or_default()
        .trim()
        .to_owned();
    Some(BrokerConfig {
        api,
        product,
        key,
        max_minutes,
        app_id,
    })
}

/// 宿主应用页保存的模式文件（应用根 `remote-mode.json`）。
/// 桌面宿主注入 `QHD_REMOTE_MODE_FILE`；未注入时按客户端安装位置推断（`<应用根>/client/`）。
fn host_mode_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("QHD_REMOTE_MODE_FILE") {
        let p = p.trim();
        if !p.is_empty() {
            return Some(std::path::PathBuf::from(p));
        }
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.join("remote-mode.json"))
}

/// 应用页当前选择的模式；文件不存在或内容无效时返回 None（按宿主注入的配置判断）。
pub fn host_mode() -> Option<String> {
    let raw = std::fs::read_to_string(host_mode_path()?).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let mode = v.get("mode")?.as_str()?.trim().to_ascii_lowercase();
    match mode.as_str() {
        "paid" => Some("paid".to_owned()),
        "free" => Some("free".to_owned()),
        _ => None,
    }
}

/// 是否配置了中继计费；未配置时保持现有直连/中继行为（开发/自建场景）。
/// 每次连接都重新读应用页模式：选择免费时，即使进程还带着旧的中继计费环境变量也按免费处理。
pub fn broker_enabled() -> bool {
    if host_mode().as_deref() == Some("free") {
        return false;
    }
    broker_config().is_some()
}

/// 免费模式（没有中继计费配置）不允许静默回退中继，避免不扣费使用中继。
pub fn block_relay_without_billing() -> bool {
    !broker_enabled()
}

/// 免费模式直连失败时给用户的提示（带原因，指向中继付费）。
pub fn no_relay_hint(reason: &str) -> String {
    format!(
        "直连失败（{reason}）。免费模式不会自动走中继，请返回千行远程应用选择「中继付费」后重新连接。"
    )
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
        let mut args = json!({ "peer_id": peer_id, "max_minutes": cfg.max_minutes });
        if !cfg.app_id.is_empty() {
            if let Some(obj) = args.as_object_mut() {
                obj.insert("app_id".to_owned(), Value::String(cfg.app_id.clone()));
            }
        }
        let out = mcp_call(&cfg, "relay.prepare", args).await?;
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
