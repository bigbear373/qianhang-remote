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
use serde_derive::{Deserialize, Serialize};
use serde_json::{json, Value};

const OPTION_API: &str = "qhd-remote-api";
const OPTION_PRODUCT: &str = "qhd-remote-product";
const OPTION_KEY: &str = "qhd-remote-key";
const OPTION_MAX_MINUTES: &str = "qhd-remote-max-minutes";

/// 计费接口（MCP）单次请求超时；重连/切换网络时偏紧的 8 秒容易误判失败。
const MCP_TIMEOUT: Duration = Duration::from_secs(12);

/// 平台内置服务器配置（加密存储，运行期还原并锁定，避免用户改配置/换公共服务器绕过计费）。
const CFG_MASK: &[u8] = &[
    0x5A, 0xA5, 0x3C, 0xC3, 0x7E, 0xE7, 0x19, 0x91, 0x2D, 0xD2, 0x4B, 0xB4, 0x66, 0x99, 0xF0, 0x0F,
];
const ENC_SERVER: &[u8] = &[
    0x3b, 0xcc, 0x12, 0xb2, 0x17, 0x86, 0x77, 0xf9, 0x4c, 0xbc, 0x2c, 0xd0, 0x0f, 0xb7, 0x93, 0x60,
    0x37,
];
const ENC_RELAY: &[u8] = &[
    0x3b, 0xcc, 0x12, 0xb2, 0x17, 0x86, 0x77, 0xf9, 0x4c, 0xbc, 0x2c, 0xd0, 0x0f, 0xb7, 0x93, 0x60,
    0x37, 0x9f, 0x0e, 0xf2, 0x4f, 0xd6, 0x2e,
];
const ENC_KEY: &[u8] = &[
    0x2e, 0x97, 0x6a, 0xb4, 0x3f, 0xbf, 0x71, 0xc1, 0x1e, 0xba, 0x1b, 0xf9, 0x16, 0xda, 0x9b, 0x62,
    0x36, 0xd0, 0x5b, 0xb5, 0x09, 0xd7, 0x55, 0xf6, 0x79, 0x98, 0x39, 0x8c, 0x1e, 0xf8, 0xba, 0x58,
    0x1d, 0xed, 0x5e, 0xab, 0x0b, 0xb7, 0x58, 0xa3, 0x06, 0x98, 0x06, 0x89,
];
const ENC_API: &[u8] = &[
    0x32, 0xd1, 0x48, 0xb3, 0x0d, 0xdd, 0x36, 0xbe, 0x4c, 0xbb, 0x65, 0xc5, 0x0f, 0xf8, 0x9e, 0x67,
    0x3b, 0xcb, 0x5b, 0xa7, 0x17, 0xc9, 0x7a, 0xfe, 0x40,
];

fn decode_cfg(bytes: &[u8]) -> String {
    bytes
        .iter()
        .enumerate()
        .map(|(i, b)| (b ^ CFG_MASK[i % CFG_MASK.len()]) as char)
        .collect()
}

pub(crate) fn default_server() -> String {
    decode_cfg(ENC_SERVER)
}
pub(crate) fn default_relay() -> String {
    decode_cfg(ENC_RELAY)
}
pub(crate) fn default_key() -> String {
    decode_cfg(ENC_KEY)
}
pub(crate) fn default_api() -> String {
    decode_cfg(ENC_API)
}

/// 平台网页地址（查看计费 / 充值 / 注册）。
pub const WEB_BASE: &str = "https://ai.qianhangdi.com";
pub const WEB_CONSUMPTION_URL: &str = "https://ai.qianhangdi.com/consumption";
pub const WEB_RECHARGE_URL: &str = "https://ai.qianhangdi.com/recharge";
pub const WEB_REGISTER_URL: &str = "https://ai.qianhangdi.com/register";

/// 跨平台客户端发布版本（无 `version.txt` 的平台用它上报设备版本 / 更新比对）。
const RELEASE_VERSION: &str = "1.3.1";
pub(crate) const RELEASE_VERSION_VALUE: &str = RELEASE_VERSION;

#[path = "qianhang_standalone.rs"]
mod standalone;
#[path = "qianhang_update.rs"]
mod update;

pub const APP_NAME: &str = "千行远程";

/// 在 load_custom_client 之后调用：锁定品牌名、内置服务器配置与隐藏项。
pub fn apply_defaults() {
    *config::APP_NAME.write().unwrap() = APP_NAME.to_owned();
    {
        let mut hard = config::HARD_SETTINGS.write().unwrap();
        // 千行远程是应用内便携分发的客户端，不提供 RustDesk 的系统安装/服务安装；
        // 隐藏主界面「未安装版本/UAC」横幅和安装入口，避免误导用户。
        hard.entry("disable-installation".to_owned())
            .or_insert_with(|| "Y".to_owned());
        // 账号登录/通讯录尚未对接平台（/api/login-options 未实现），
        // 隐藏客户端自带的登录/账号入口，避免用户点击后看到解析错误。
        hard.entry("disable-account".to_owned())
            .or_insert_with(|| "Y".to_owned());
        // 关于页隐藏 powered-by 等上游入口，只保留千行远程与 AGPL 源码链接。
        hard.entry("hide-powered-by-me".to_owned())
            .or_insert_with(|| "Y".to_owned());
    }
    // 隐藏服务器/网络/代理/WebSocket 配置入口，只保留 ID 显示。
    {
        let mut builtin = config::BUILTIN_SETTINGS.write().unwrap();
        for k in [
            "hide-server-settings",
            "hide-network-settings",
            "hide-proxy-settings",
            "hide-websocket-settings",
        ] {
            builtin.insert(k.to_owned(), "Y".to_owned());
        }
    }
    // 内置服务器配置强制写入 OVERWRITE_SETTINGS（优先于用户配置并禁止改写，防恶意替换/绕过计费）。
    {
        let api = default_api();
        let mut ow = config::OVERWRITE_SETTINGS.write().unwrap();
        ow.insert("custom-rendezvous-server".to_owned(), default_server());
        ow.insert("relay-server".to_owned(), default_relay());
        ow.insert("key".to_owned(), default_key());
        ow.insert("api-server".to_owned(), api.clone());
        ow.insert(OPTION_API.to_owned(), api);
    }
    // 开源 hbbs 只通过 UDP 21116 管理在线注册（TCP 上 RegisterPk 返回 NOT_SUPPORT），
    // 保持上游默认的 UDP 注册，不要设置 disable-udp。
    // 界面文案统一中文：固定语言，避免系统语言为英文时夹杂 RustDesk 英文文案。
    if config::LocalConfig::get_option("lang").trim() != "zh-cn" {
        config::LocalConfig::set_option("lang".to_owned(), "zh-cn".to_owned());
    }
    start_device_heartbeat();
}

static DEVICE_HEARTBEAT_STARTED: AtomicBool = AtomicBool::new(false);
static ACCOUNT_NAME: RwLock<String> = RwLock::new(String::new());

/// 返回账号昵称（设备心跳响应写入；空串表示未登录或未绑定）。
pub fn account_name() -> String {
    ACCOUNT_NAME.read().unwrap().clone()
}

/// 已登录桌面端启动客户端时，宿主注入 QHD_REMOTE_DEVICE_TOKEN；
/// 独立模式（macOS / Android）从本地配置读取登录后拿到的设备令牌。
/// 后台每 60 秒上报 peer_id/名称/系统，把设备绑定到账号并刷新在线状态；
/// 没有令牌时跳过本轮（独立模式登录后下一轮自动生效）。
pub fn start_device_heartbeat() {
    if DEVICE_HEARTBEAT_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        loop {
            let token = standalone::heartbeat_token();
            if !token.is_empty() {
                let api = std::env::var("QHD_REMOTE_API")
                    .ok()
                    .map(|v| v.trim().to_owned())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| {
                        let v = config::Config::get_option("api-server").trim().to_owned();
                        if v.is_empty() {
                            default_api()
                        } else {
                            v
                        }
                    });
                let url = format!("{}/user/remote/device/register", api.trim_end_matches('/'));
                let header = format!("Authorization: Bearer {}", token);
                let id = config::Config::get_id();
                if !id.trim().is_empty() {
                    let body = json!({
                        "peer_id": id,
                        "name": crate::common::hostname(),
                        "platform": std::env::consts::OS,
                        "version": client_version(),
                    })
                    .to_string();
                    match crate::post_request_sync(url, body, &header) {
                        Ok(text) => {
                            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                            let ok = v.get("ok").and_then(Value::as_bool);
                            if ok == Some(false) {
                                let msg = v
                                    .get("error")
                                    .and_then(|e| e.get("message"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned();
                                if msg.contains("下线")
                                    || msg.contains("停用")
                                    || msg.contains("封禁")
                                {
                                    standalone::set_blocked(&msg);
                                    *ACCOUNT_NAME.write().unwrap() = String::new();
                                } else {
                                    log::debug!("device heartbeat rejected: {}", msg);
                                }
                            } else {
                                standalone::clear_blocked();
                                let data = v.get("data").unwrap_or(&v);
                                let name = data
                                    .get("account")
                                    .and_then(|a| a.get("nickname"))
                                    .and_then(|n| n.as_str())
                                    .unwrap_or("");
                                if !name.is_empty() {
                                    *ACCOUNT_NAME.write().unwrap() = name.to_owned();
                                }
                                if let Some(w) = data
                                    .get("warnings")
                                    .and_then(Value::as_array)
                                    .and_then(|arr| arr.first())
                                {
                                    let wid = w
                                        .get("id")
                                        .and_then(Value::as_i64)
                                        .map(|n| n.to_string())
                                        .or_else(|| {
                                            w.get("id").and_then(Value::as_str).map(str::to_owned)
                                        })
                                        .unwrap_or_default();
                                    if !wid.is_empty() && standalone::last_warning_id() != wid {
                                        standalone::set_warning(w);
                                    }
                                }
                            }
                        }
                        Err(e) => log::debug!("device heartbeat failed: {}", e),
                    }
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
        .unwrap_or_else(|| RELEASE_VERSION.to_owned())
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
    let env_api = env_or(OPTION_API, "QHD_REMOTE_API");
    let env_product = env_or(OPTION_PRODUCT, "QHD_REMOTE_PRODUCT");
    let env_key = env_or(OPTION_KEY, "QHD_REMOTE_API_KEY");
    let env_max = env_or(OPTION_MAX_MINUTES, "QHD_REMOTE_MAX_MINUTES");
    let env_app_id = std::env::var("QHD_REMOTE_APP_ID")
        .unwrap_or_default()
        .trim()
        .to_owned();
    // 独立模式（各平台通用，含 Windows 客户端内登录）：已登录独立模式时优先本地档位/密钥；
    // 未登录独立模式时兼容旧桌面宿主的环境变量注入（env 优先）。
    let stored = if standalone::logged_in() || env_product.is_empty() || env_key.is_empty() {
        standalone::paid_broker()
    } else {
        None
    };
    let api = if let Some(s) = stored
        .as_ref()
        .map(|s| s.api.as_str())
        .filter(|s| !s.is_empty())
    {
        s.to_owned()
    } else if !env_api.is_empty() {
        env_api
    } else {
        default_api()
    };
    let product = if let Some(p) = stored
        .as_ref()
        .map(|s| s.product.clone())
        .filter(|p| !p.is_empty())
    {
        p
    } else {
        env_product
    };
    let key = if let Some(k) = stored
        .as_ref()
        .map(|s| s.key.clone())
        .filter(|k| !k.is_empty())
    {
        k
    } else {
        env_key
    };
    if product.is_empty() || key.is_empty() {
        return None;
    }
    let max_minutes_raw = if let Some(s) = stored.as_ref() {
        s.max_minutes.to_string()
    } else if !env_max.is_empty() {
        env_max
    } else {
        String::new()
    };
    let max_minutes = max_minutes_raw.parse::<u32>().unwrap_or(60).clamp(1, 1440);
    let app_id = if let Some(s) = stored {
        s.app_id
    } else {
        env_app_id
    };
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

fn host_mode_file() -> Option<String> {
    let raw = std::fs::read_to_string(host_mode_path()?).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let mode = v.get("mode")?.as_str()?.trim().to_ascii_lowercase();
    match mode.as_str() {
        "paid" => Some("paid".to_owned()),
        "free" => Some("free".to_owned()),
        _ => None,
    }
}

/// 当前选择的模式：宿主模式文件优先（旧桌面宿主兼容），否则回落独立模式配置
/// （配置不存在时返回 None，按宿主注入的配置/默认免费判断）。
pub fn host_mode() -> Option<String> {
    // 客户端内已登录：以客户端里选的模式为准；未登录时沿用旧宿主 remote-mode.json。
    if standalone::logged_in() {
        if let Some(mode) = standalone::stored_mode() {
            return Some(mode);
        }
    }
    if let Some(mode) = host_mode_file() {
        return Some(mode);
    }
    standalone::stored_mode()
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

/// 是否已登录（独立模式本地登录态；旧桌面宿主注入设备令牌也视为已登录）。
pub fn remote_logged_in() -> bool {
    standalone::hosted_active() || standalone::logged_in()
}

/// 未登录或被管理员下线时禁止发起连接。
pub fn remote_can_connect() -> bool {
    remote_logged_in() && !standalone::is_blocked()
}

/// 独立模式（非 Windows 端设置页）的账号/模式/档位操作，返回 JSON 字符串。
pub fn remote_status() -> String {
    standalone::remote_status()
}

pub fn remote_send_sms(phone: &str) -> String {
    standalone::remote_send_sms(phone)
}

pub fn remote_login_sms(phone: &str, code: &str) -> String {
    standalone::remote_login_sms(phone, code)
}

pub fn remote_login_password(
    account: &str,
    password: &str,
    captcha_id: &str,
    captcha_code: &str,
) -> String {
    standalone::remote_login_password(account, password, captcha_id, captcha_code)
}

pub fn remote_captcha() -> String {
    standalone::remote_captcha()
}

pub fn remote_logout() -> String {
    standalone::remote_logout()
}

pub fn remote_tiers() -> String {
    standalone::remote_tiers()
}

pub fn remote_set_mode(
    mode: &str,
    product_id: i64,
    product_public_id: &str,
    tier_name: &str,
    max_minutes: i64,
) -> String {
    standalone::remote_set_mode(mode, product_id, product_public_id, tier_name, max_minutes)
}

pub fn remote_ack_warning(id: &str) -> String {
    standalone::remote_ack_warning(id)
}

pub fn remote_set_pref(key: &str, value: &str) -> String {
    standalone::remote_set_pref(key, value)
}

pub fn remote_balance() -> String {
    standalone::remote_balance()
}

pub fn remote_check_update() -> String {
    update::check_update()
}

pub fn remote_download_update() -> String {
    update::start_download()
}

pub fn remote_install_update() -> String {
    update::start_install()
}

pub fn remote_update_status() -> String {
    update::status()
}

pub fn remote_quit() {
    update::quit_app()
}

/// 免费模式直连失败时给用户的提示（带原因，指向中继付费）。
pub fn no_relay_hint(reason: &str) -> String {
    format!(
        "直连失败（{reason}）。免费 P2P 不会自动走中继，请重新连接并选择「中继付费」。"
    )
}

/// 把中继计费接口（prepare/activate）的原始错误转成用户可读提示，保留后端真实原因。
/// 原先把所有失败都显示成「请检查余额或客户端配置」，无法区分并发上限、余额、服务异常。
pub fn relay_error_hint(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if raw.contains("余额不足") {
        return format!("中继计费余额不足（{raw}），请充值后重试");
    }
    if raw.contains("同时最多") {
        return format!("{raw}，请稍后重试，或在「设置 → 连接通道」结束其他会话");
    }
    if raw.contains("会话已结束") || raw.contains("未找到") || lower.contains(" 404") {
        return "会话已失效，请重新连接".to_owned();
    }
    if raw.contains("未上架") || raw.contains("档位") || raw.contains("未配置中继节点")
    {
        return format!("中继档位配置异常（{raw}），请在「设置 → 连接通道」重新选择档位");
    }
    if lower.contains("401")
        || lower.contains("403")
        || raw.contains("授权")
        || raw.contains("密钥")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
    {
        return "计费授权已失效，请在「设置 → 连接通道」重新选择档位后重试".to_owned();
    }
    if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("error sending request")
        || lower.contains("服务异常")
        || lower.contains("internal error")
    {
        return "中继计费服务暂时不可用，请稍后重试".to_owned();
    }
    format!("中继计费失败：{raw}")
}

/// 待补发的计费收尾请求（cancel/stop）。发送失败时落盘，下次 prepare 前重试。
#[derive(Serialize, Deserialize, Clone)]
struct PendingRelayOp {
    action: String, // cancel | stop
    session_id: String,
    #[serde(default)]
    duration_seconds: u64,
    #[serde(default)]
    attempts: u32,
}

/// 同一条收尾请求最多重发次数；超过后放弃，避免永久失败的条目每次连接都重试。
const MAX_PENDING_ATTEMPTS: u32 = 5;

static PENDING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn pending_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("QHD_REMOTE_PENDING_FILE") {
        let p = p.trim();
        if !p.is_empty() {
            return std::path::PathBuf::from(p);
        }
    }
    config::Config::path("qhd-remote-pending.json")
}

fn load_pending() -> Vec<PendingRelayOp> {
    std::fs::read_to_string(pending_path())
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<PendingRelayOp>>(&raw).ok())
        .unwrap_or_default()
}

fn save_pending(ops: &[PendingRelayOp]) {
    let path = pending_path();
    if ops.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(data) = serde_json::to_vec(ops) {
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn enqueue_pending(action: &str, session_id: &str, duration_seconds: u64) {
    let _g = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ops = load_pending();
    if ops
        .iter()
        .any(|o| o.action == action && o.session_id == session_id)
    {
        return;
    }
    ops.push(PendingRelayOp {
        action: action.to_owned(),
        session_id: session_id.to_owned(),
        duration_seconds,
        attempts: 0,
    });
    save_pending(&ops);
}

fn bump_pending_attempts(action: &str, session_id: &str) -> u32 {
    let _g = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ops = load_pending();
    let mut attempts = 0;
    for o in ops.iter_mut() {
        if o.action == action && o.session_id == session_id {
            o.attempts = o.attempts.saturating_add(1);
            attempts = o.attempts;
        }
    }
    save_pending(&ops);
    attempts
}

fn remove_pending(action: &str, session_id: &str) {
    let _g = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ops = load_pending();
    let before = ops.len();
    ops.retain(|o| !(o.action == action && o.session_id == session_id));
    if ops.len() != before {
        save_pending(&ops);
    }
}

/// 发送失败是否属于「会话已到终态/不存在」，无需再重试。
fn is_terminal_relay_error(msg: &str) -> bool {
    msg.contains("会话已结束") || msg.contains("不能按直连取消") || msg.contains("未找到")
}

/// 重发上一轮未送达的 cancel/stop；成功的条目移出队列，失败的计数留待下次。
async fn flush_pending(cfg: &BrokerConfig) {
    let ops = {
        let _g = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load_pending()
    };
    for op in ops {
        let (tool, args) = match op.action.as_str() {
            "cancel" => ("relay.cancel", json!({ "session_id": &op.session_id })),
            "stop" => (
                "relay.stop",
                json!({ "session_id": &op.session_id, "duration_seconds": op.duration_seconds }),
            ),
            _ => continue,
        };
        match mcp_call(cfg, tool, args).await {
            Ok(_) => remove_pending(&op.action, &op.session_id),
            Err(err) => {
                let msg = err.to_string();
                if is_terminal_relay_error(&msg) {
                    remove_pending(&op.action, &op.session_id);
                    continue;
                }
                let attempts = bump_pending_attempts(&op.action, &op.session_id);
                if attempts >= MAX_PENDING_ATTEMPTS {
                    log::warn!(
                        "qhd remote pending {} {} 重试 {} 次仍失败，放弃：{}",
                        tool,
                        op.session_id,
                        attempts,
                        msg
                    );
                    remove_pending(&op.action, &op.session_id);
                } else {
                    log::warn!("qhd remote pending {} retry failed: {}", tool, msg);
                }
            }
        }
    }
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
        // 重连前先冲刷上一轮未送达的 cancel/stop，避免新旧会话同时占名额或重复冻结。
        flush_pending(&cfg).await;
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

    /// 会话当前是否已处于 active：activate 响应丢失时用它确认，避免误取消已计费的会话。
    pub async fn status_active(&self) -> Result<bool> {
        let out = mcp_call(
            &self.cfg,
            "relay.status",
            json!({ "session_id": self.session_id }),
        )
        .await?;
        Ok(out.get("status").and_then(Value::as_str) == Some("active"))
    }

    pub async fn cancel(self) -> Result<()> {
        let res = mcp_call(
            &self.cfg,
            "relay.cancel",
            json!({ "session_id": self.session_id }),
        )
        .await;
        match res {
            Ok(_) => {
                remove_pending("cancel", &self.session_id);
                Ok(())
            }
            Err(err) => {
                // 释放预授权失败：落盘排队，下次连接前重试，避免 hold 白占 30 分钟。
                enqueue_pending("cancel", &self.session_id, 0);
                Err(err)
            }
        }
    }

    pub async fn stop(self) -> Result<()> {
        let duration_seconds = self.started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let res = mcp_call(
            &self.cfg,
            "relay.stop",
            json!({
                "session_id": self.session_id,
                "duration_seconds": duration_seconds,
            }),
        )
        .await;
        match res {
            Ok(_) => {
                remove_pending("stop", &self.session_id);
                Ok(())
            }
            Err(err) => {
                // 结算失败：落盘排队重试（stop 按 usage_id 幂等），避免会话挂到失联 Sweep。
                enqueue_pending("stop", &self.session_id, duration_seconds);
                Err(err)
            }
        }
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
    let client = reqwest::Client::builder().timeout(MCP_TIMEOUT).build()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::{Duration, Instant};

    // 环境变量是进程级的：所有涉及 QHD_REMOTE_* 的测试串行执行。
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn lock_env() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    struct EnvGuard {
        keys: Vec<&'static str>,
    }

    impl EnvGuard {
        fn set(pairs: &[(&'static str, &str)]) -> Self {
            let mut keys = Vec::new();
            for (k, v) in pairs {
                std::env::set_var(k, v);
                keys.push(*k);
            }
            Self { keys }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for k in &self.keys {
                std::env::remove_var(k);
            }
        }
    }

    struct MockReply {
        body: &'static str,
        delay_ms: u64,
    }

    fn find_headers_end(buf: &[u8]) -> Option<usize> {
        buf.windows(4).position(|w| w == b"\r\n\r\n")
    }

    fn read_http_request(stream: &mut TcpStream) -> String {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if let Some(pos) = find_headers_end(&data) {
                let head = String::from_utf8_lossy(&data[..pos]).to_ascii_lowercase();
                let cl = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if data.len() >= pos + 4 + cl {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&data).into_owned()
    }

    /// 按顺序对每个 TCP 连接回一条固定 JSON；记录收到的原始请求。
    fn spawn_mock(
        replies: Vec<MockReply>,
    ) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        let addr = listener.local_addr().expect("mock addr");
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_in = captured.clone();
        let handle = thread::spawn(move || {
            for reply in replies {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let req = read_http_request(&mut stream);
                captured_in.lock().unwrap().push(req);
                if reply.delay_ms > 0 {
                    thread::sleep(Duration::from_millis(reply.delay_ms));
                }
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    reply.body.len(),
                    reply.body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), captured, handle)
    }

    static PENDING_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn broker_env(url: &str) -> EnvGuard {
        let pending = std::env::temp_dir().join(format!(
            "qhd-pending-{}-{}.json",
            std::process::id(),
            PENDING_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_file(&pending);
        let pending = pending.to_string_lossy().into_owned();
        EnvGuard::set(&[
            ("QHD_REMOTE_API", url),
            ("QHD_REMOTE_PRODUCT", "pa_test"),
            ("QHD_REMOTE_API_KEY", "qhdok_1.secret"),
            ("QHD_REMOTE_MAX_MINUTES", "60"),
            ("QHD_REMOTE_PENDING_FILE", &pending),
        ])
    }

    const OK_PREPARE: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{}"}],"isError":false,"structuredContent":{"session_id":"rs_test","token":"tok","relay_addr":"relay.test:21117","max_minutes":60}}}"#;
    const OK_ACTIVATE: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{}"}],"isError":false,"structuredContent":{"session_id":"rs_test","status":"active"}}}"#;
    const OK_STOP: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{}"}],"isError":false,"structuredContent":{"session_id":"rs_test","status":"ended"}}}"#;
    const OK_CANCEL: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{}"}],"isError":false,"structuredContent":{"ok":true}}}"#;

    #[tokio::test]
    async fn prepare_reads_structured_content_and_sends_expected_request() {
        let _guard = lock_env();
        let (url, captured, handle) = spawn_mock(vec![MockReply {
            body: OK_PREPARE,
            delay_ms: 0,
        }]);
        let _env = broker_env(&url);
        let session = RelaySession::prepare("peer-1")
            .await
            .expect("prepare 不应报错")
            .expect("应返回会话");
        assert_eq!(session.session_id, "rs_test");
        let req = captured.lock().unwrap()[0].clone();
        assert!(req.starts_with("POST /v1/mcp/pa_test "), "{req}");
        assert!(
            req.to_ascii_lowercase()
                .contains("authorization: bearer qhdok_1.secret"),
            "应携带完整 qhdok_ 密钥：{req}"
        );
        assert!(req.contains(r#""name":"relay.prepare""#), "{req}");
        assert!(req.contains(r#""peer_id":"peer-1""#), "{req}");
        assert!(req.contains(r#""max_minutes":60"#), "{req}");
        handle.join().unwrap();
    }

    // 409 并发上限：后端错误 message 必须原样透出（不能只当成“计费不可用”）。
    #[tokio::test]
    async fn prepare_error_exposes_server_message() {
        let _guard = lock_env();
        let body = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"同时最多 2 个远程会话","data":{"code":40901,"http_status":409}}}"#;
        let (url, _captured, handle) = spawn_mock(vec![MockReply { body, delay_ms: 0 }]);
        let _env = broker_env(&url);
        let err = RelaySession::prepare("peer-1")
            .await
            .err()
            .expect("409 应失败");
        let msg = err.to_string();
        assert!(msg.contains("relay.prepare 失败"), "{msg}");
        assert!(msg.contains("同时最多 2 个远程会话"), "{msg}");
        handle.join().unwrap();
    }

    // 402 余额不足：activate 失败时透出真实余额文案。
    #[tokio::test]
    async fn activate_insufficient_funds_exposes_message() {
        let _guard = lock_env();
        let body = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"可用余额不足：需要 14400000µ¥，可用 1000000µ¥","data":{"code":40201,"required":14400000,"available":1000000}}}"#;
        let (url, captured, handle) = spawn_mock(vec![
            MockReply {
                body: OK_PREPARE,
                delay_ms: 0,
            },
            MockReply { body, delay_ms: 0 },
        ]);
        let _env = broker_env(&url);
        let session = RelaySession::prepare("peer-1")
            .await
            .expect("prepare 应成功")
            .expect("应返回会话");
        let err = session.activate().await.err().expect("activate 应失败");
        let msg = err.to_string();
        assert!(msg.contains("relay.activate 失败"), "{msg}");
        assert!(msg.contains("可用余额不足"), "{msg}");
        let reqs = captured.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert!(
            reqs[1].contains(r#""name":"relay.activate""#),
            "{}",
            reqs[1]
        );
        assert!(reqs[1].contains(r#""session_id":"rs_test""#), "{}", reqs[1]);
        handle.join().unwrap();
    }

    // 正常生命周期：prepare → activate → stop 三次调用与参数。
    #[tokio::test]
    async fn prepare_activate_stop_sends_expected_calls() {
        let _guard = lock_env();
        let (url, captured, handle) = spawn_mock(vec![
            MockReply {
                body: OK_PREPARE,
                delay_ms: 0,
            },
            MockReply {
                body: OK_ACTIVATE,
                delay_ms: 0,
            },
            MockReply {
                body: OK_STOP,
                delay_ms: 0,
            },
        ]);
        let _env = broker_env(&url);
        let mut session = RelaySession::prepare("peer-1")
            .await
            .expect("prepare")
            .expect("session");
        session.activate().await.expect("activate");
        session.mark_started();
        session.stop().await.expect("stop");
        let reqs = captured.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3);
        assert!(
            reqs[1].contains(r#""name":"relay.activate""#),
            "{}",
            reqs[1]
        );
        assert!(reqs[2].contains(r#""name":"relay.stop""#), "{}", reqs[2]);
        assert!(reqs[2].contains(r#""session_id":"rs_test""#), "{}", reqs[2]);
        assert!(reqs[2].contains(r#""duration_seconds":"#), "{}", reqs[2]);
        handle.join().unwrap();
    }

    // 直连成功走 cancel：参数携带 session_id。
    #[tokio::test]
    async fn cancel_sends_expected_call() {
        let _guard = lock_env();
        let (url, captured, handle) = spawn_mock(vec![
            MockReply {
                body: OK_PREPARE,
                delay_ms: 0,
            },
            MockReply {
                body: OK_CANCEL,
                delay_ms: 0,
            },
        ]);
        let _env = broker_env(&url);
        let session = RelaySession::prepare("peer-1")
            .await
            .expect("prepare")
            .expect("session");
        session.cancel().await.expect("cancel");
        let reqs = captured.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[1].contains(r#""name":"relay.cancel""#), "{}", reqs[1]);
        assert!(reqs[1].contains(r#""session_id":"rs_test""#), "{}", reqs[1]);
        handle.join().unwrap();
    }

    // mcp_call 12 秒超时：服务端不响应时应返回错误（不能无限挂住）。
    #[tokio::test]
    async fn prepare_times_out_after_twelve_seconds() {
        let _guard = lock_env();
        let (url, _captured, _handle) = spawn_mock(vec![MockReply {
            body: OK_PREPARE,
            delay_ms: 13_000,
        }]);
        let _env = broker_env(&url);
        let start = Instant::now();
        let err = RelaySession::prepare("peer-1")
            .await
            .err()
            .expect("超时应返回错误");
        assert!(
            start.elapsed() >= Duration::from_secs(11),
            "应在约 12 秒超时，实际 {:?}",
            start.elapsed()
        );
        assert!(!err.to_string().is_empty());
    }

    #[test]
    fn relay_error_hint_classifies_failures() {
        assert!(
            relay_error_hint("relay.prepare 失败：同时最多 2 个远程会话")
                .contains("同时最多 2 个远程会话")
        );
        let balance =
            relay_error_hint("relay.prepare 失败：可用余额不足：需要 14400000µ¥，可用 1000000µ¥");
        assert!(balance.contains("余额不足"), "{balance}");
        assert_eq!(
            relay_error_hint("relay.activate 失败：会话已结束，不能激活"),
            "会话已失效，请重新连接"
        );
        assert!(
            relay_error_hint("error sending request for url (http://x): operation timed out")
                .contains("暂时不可用")
        );
        assert!(
            relay_error_hint("relay.prepare 失败：远程中继服务异常，请稍后重试")
                .contains("暂时不可用")
        );
        assert!(relay_error_hint("MCP 响应不是 JSON（401 Unauthorized）：x").contains("授权"));
        assert!(relay_error_hint("relay.stop 失败：别的问题").contains("别的问题"));
    }

    // cancel 发送失败会落盘排队；下一次 prepare 前先重发 cancel，成功后清空队列。
    #[tokio::test]
    async fn cancel_failure_enqueues_and_next_prepare_flushes() {
        let _guard = lock_env();
        let err_body = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"Internal error","data":"远程中继服务异常，请稍后重试"}}"#;
        let (url, captured, handle) = spawn_mock(vec![
            MockReply {
                body: OK_PREPARE,
                delay_ms: 0,
            },
            MockReply {
                body: err_body,
                delay_ms: 0,
            },
            MockReply {
                body: OK_CANCEL,
                delay_ms: 0,
            },
            MockReply {
                body: OK_PREPARE,
                delay_ms: 0,
            },
        ]);
        let _env = broker_env(&url);
        let session = RelaySession::prepare("peer-1")
            .await
            .expect("prepare")
            .expect("session");
        let err = session.cancel().await.err().expect("cancel 应失败");
        assert!(err.to_string().contains("Internal error"), "{err}");
        let file = pending_path();
        let raw = std::fs::read_to_string(&file).expect("应写入 pending 文件");
        assert!(
            raw.contains("\"cancel\"") && raw.contains("rs_test"),
            "{raw}"
        );

        let next = RelaySession::prepare("peer-2")
            .await
            .expect("第二次 prepare")
            .expect("session");
        assert_eq!(next.session_id, "rs_test");
        assert!(!file.exists(), "flush 成功后应删除 pending 文件");
        let reqs = captured.lock().unwrap().clone();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[2].contains(r#""name":"relay.cancel""#), "{}", reqs[2]);
        assert!(reqs[2].contains(r#""session_id":"rs_test""#), "{}", reqs[2]);
        assert!(reqs[3].contains(r#""name":"relay.prepare""#), "{}", reqs[3]);
        handle.join().unwrap();
    }

    // 应用页选择免费时，即使进程环境变量仍带计费配置也按免费处理；每次调用重新读文件。
    #[test]
    fn host_mode_free_overrides_broker_env() {
        let _guard = lock_env();
        let dir = std::env::temp_dir().join(format!("qhd-mode-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mode_file = dir.join("remote-mode.json");
        std::fs::write(&mode_file, r#"{"mode":"free","max_minutes":60}"#).unwrap();
        let _env = EnvGuard::set(&[
            ("QHD_REMOTE_PRODUCT", "pa_test"),
            ("QHD_REMOTE_API_KEY", "qhdok_1.secret"),
            ("QHD_REMOTE_MODE_FILE", mode_file.to_str().unwrap()),
        ]);
        assert_eq!(host_mode().as_deref(), Some("free"));
        assert!(!broker_enabled());
        assert!(block_relay_without_billing());

        // 应用页切回付费后，同进程下一次调用立即生效。
        std::fs::write(&mode_file, r#"{"mode":"paid"}"#).unwrap();
        assert_eq!(host_mode().as_deref(), Some("paid"));
        assert!(broker_enabled());
        assert!(!block_relay_without_billing());

        drop(_env);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_mode_missing_returns_none() {
        let _guard = lock_env();
        let _env = EnvGuard::set(&[
            ("QHD_REMOTE_PRODUCT", "pa_test"),
            ("QHD_REMOTE_API_KEY", "qhdok_1.secret"),
            (
                "QHD_REMOTE_MODE_FILE",
                "Z:/definitely-not-exist/remote-mode.json",
            ),
            (
                "QHD_REMOTE_STANDALONE_FILE",
                "Z:/definitely-not-exist/qhd-remote.json",
            ),
        ]);
        assert_eq!(host_mode(), None);
        assert!(broker_enabled());
    }

    #[cfg(not(target_os = "windows"))]
    fn standalone_temp_file(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "qhd-standalone-{}-{}-{}",
            tag,
            std::process::id(),
            PENDING_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("qhd-remote.json")
    }

    // 独立模式（非 Windows）：配置文件里的模式/密钥驱动连接行为，切免费立即生效。
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn standalone_config_drives_mode_and_broker() {
        let _guard = lock_env();
        let file = standalone_temp_file("broker");
        std::fs::write(
            &file,
            r#"{"mode":"paid","product_id":7,"product_public_id":"pa_tier","tier_name":"流畅","max_minutes":45,"api_key":"qhdok_1.secret","api":"http://127.0.0.1:9"}"#,
        )
        .unwrap();
        let _env = EnvGuard::set(&[
            ("QHD_REMOTE_STANDALONE_FILE", file.to_str().unwrap()),
            (
                "QHD_REMOTE_MODE_FILE",
                "Z:/definitely-not-exist/remote-mode.json",
            ),
        ]);
        assert_eq!(host_mode().as_deref(), Some("paid"));
        assert!(broker_enabled());
        let cfg = broker_config().expect("独立付费配置应生效");
        assert_eq!(cfg.product, "pa_tier");
        assert_eq!(cfg.key, "qhdok_1.secret");
        assert_eq!(cfg.max_minutes, 45);
        assert_eq!(cfg.api, "http://127.0.0.1:9");

        std::fs::write(
            &file,
            r#"{"mode":"free","product_id":7,"product_public_id":"pa_tier","api_key":"qhdok_1.secret"}"#,
        )
        .unwrap();
        assert_eq!(host_mode().as_deref(), Some("free"));
        assert!(!broker_enabled());
        assert!(block_relay_without_billing());

        drop(_env);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    // 切免费模式会落盘并回传状态；未登录时不需要网络。
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn standalone_set_free_mode_persists() {
        let _guard = lock_env();
        let file = standalone_temp_file("free");
        let _env = EnvGuard::set(&[
            ("QHD_REMOTE_STANDALONE_FILE", file.to_str().unwrap()),
            (
                "QHD_REMOTE_MODE_FILE",
                "Z:/definitely-not-exist/remote-mode.json",
            ),
        ]);
        let out = remote_set_mode("free", 3, "pa_x", "高清", 30);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v.get("ok").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("mode").and_then(Value::as_str), Some("free"));
        let raw = std::fs::read_to_string(&file).expect("应写入独立配置");
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.get("mode").and_then(Value::as_str), Some("free"));
        assert_eq!(
            saved.get("product_public_id").and_then(Value::as_str),
            Some("pa_x")
        );

        drop(_env);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
