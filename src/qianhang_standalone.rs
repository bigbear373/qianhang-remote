//! 独立模式配置与账号操作（无桌面宿主的端：macOS / Android）。
//!
//! Windows 由千行数智桌面宿主通过环境变量 + `remote-mode.json` 注入模式和计费密钥；
//! 其他端没有宿主，由客户端内设置页完成：平台账号登录 → 选模式/档位 → 按设备开通
//! 开放商品密钥 + 设备令牌，状态保存在配置目录 `qhd-remote.json`，
//! 连接时由 `qianhang::host_mode` / `broker_config` 读取。

use std::sync::Mutex;

use hbb_common::anyhow::Result;
use hbb_common::config;
use hbb_common::log;
use serde_derive::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{account_name, client_version, host_mode, ACCOUNT_NAME};

#[derive(Clone, Serialize, Deserialize, Default)]
struct StandaloneConfig {
    #[serde(default)]
    api: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    product_id: i64,
    #[serde(default)]
    product_public_id: String,
    #[serde(default)]
    tier_name: String,
    #[serde(default)]
    max_minutes: i64,
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    app_id: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    device_token: String,
    #[serde(default)]
    account: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    blocked: bool,
    #[serde(default)]
    block_reason: String,
    #[serde(default)]
    warning: Option<Value>,
    #[serde(default)]
    last_warning_id: String,
    /// 客户端内主动退出登录后忽略旧桌面宿主注入的登录态/令牌，直到客户端内重新登录。
    #[serde(default)]
    ignore_host: bool,
    /// 上次登录使用的账号（手机号/邮箱），用于登录页回填。
    #[serde(default)]
    last_account: String,
    /// 上次登录方式：password | sms。
    #[serde(default)]
    login_method: String,
    /// 已选择「稍后」的更新版本与日期（同版本当天不再反复弹窗）。
    #[serde(default)]
    skipped_update_version: String,
    #[serde(default)]
    skipped_update_day: String,
    /// 登录态失效提示（刷新令牌失败时写入，展示在登录页）。
    #[serde(default)]
    session_notice: String,
}

pub(super) struct StoredBroker {
    pub api: String,
    pub product: String,
    pub key: String,
    pub max_minutes: u32,
    pub app_id: String,
}

struct ApiError {
    status: u16,
    message: String,
}

static SAVE_LOCK: Mutex<()> = Mutex::new(());

fn config_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("QHD_REMOTE_STANDALONE_FILE") {
        let p = p.trim();
        if !p.is_empty() {
            return std::path::PathBuf::from(p);
        }
    }
    config::Config::path("qhd-remote.json")
}

fn load() -> Option<StandaloneConfig> {
    let raw = std::fs::read_to_string(config_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save(cfg: &StandaloneConfig) -> Result<()> {
    let _g = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(cfg)?;
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub(super) fn stored_mode() -> Option<String> {
    load().map(|c| {
        if c.mode.trim().eq_ignore_ascii_case("paid") {
            "paid".to_owned()
        } else {
            "free".to_owned()
        }
    })
}

pub(super) fn paid_broker() -> Option<StoredBroker> {
    let cfg = load()?;
    if !cfg.mode.trim().eq_ignore_ascii_case("paid") {
        return None;
    }
    let product = cfg.product_public_id.trim().to_owned();
    let key = cfg.api_key.trim().to_owned();
    if product.is_empty() || key.is_empty() {
        return None;
    }
    Some(StoredBroker {
        api: cfg.api.trim().to_owned(),
        product,
        key,
        max_minutes: if cfg.max_minutes > 0 {
            cfg.max_minutes as u32
        } else {
            60
        },
        app_id: cfg.app_id.trim().to_owned(),
    })
}

pub(super) fn device_token() -> String {
    load()
        .map(|c| c.device_token.trim().to_owned())
        .unwrap_or_default()
}

pub(super) fn logged_in() -> bool {
    load()
        .map(|c| !c.access_token.trim().is_empty())
        .unwrap_or(false)
}

pub(super) fn is_blocked() -> bool {
    load().map(|c| c.blocked).unwrap_or(false)
}

pub(super) fn set_blocked(reason: &str) {
    let mut cfg = load().unwrap_or_default();
    if !cfg.blocked || cfg.block_reason != reason {
        cfg.blocked = true;
        cfg.block_reason = reason.trim().to_owned();
        if let Err(e) = save(&cfg) {
            log::debug!("save blocked state failed: {}", e);
        }
    }
}

pub(super) fn clear_blocked() {
    let mut cfg = load().unwrap_or_default();
    if cfg.blocked || !cfg.block_reason.is_empty() {
        cfg.blocked = false;
        cfg.block_reason.clear();
        if let Err(e) = save(&cfg) {
            log::debug!("clear blocked state failed: {}", e);
        }
    }
}

pub(super) fn last_warning_id() -> String {
    load().map(|c| c.last_warning_id).unwrap_or_default()
}

pub(super) fn set_warning(w: &Value) {
    let mut cfg = load().unwrap_or_default();
    if cfg.warning.as_ref() != Some(w) {
        cfg.warning = Some(w.clone());
        if let Err(e) = save(&cfg) {
            log::debug!("save warning failed: {}", e);
        }
    }
}

fn resolve_api(cfg: &StandaloneConfig) -> String {
    for raw in [
        std::env::var("QHD_REMOTE_API").unwrap_or_default(),
        cfg.api.clone(),
        config::Config::get_option("api-server"),
    ] {
        let v = raw.trim().trim_end_matches('/').to_owned();
        if !v.is_empty() {
            return v;
        }
    }
    super::default_api().trim_end_matches('/').to_owned()
}

fn ok_json(mut v: Value) -> String {
    if let Some(obj) = v.as_object_mut() {
        obj.insert("ok".to_owned(), json!(true));
    }
    v.to_string()
}

fn err_json(msg: &str) -> String {
    json!({ "ok": false, "error": msg }).to_string()
}

/// 统一走 crate 的 HTTP 封装（超时 12s、代理/TLS 策略与客户端其他请求一致）。
/// 返回解包后的 `data`；错误保留 HTTP 状态码，供 401 刷新令牌判断。
fn request(
    method: &str,
    url: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> std::result::Result<Value, ApiError> {
    let mut headers = serde_json::Map::new();
    headers.insert("Content-Type".to_owned(), json!("application/json"));
    headers.insert("Accept".to_owned(), json!("application/json"));
    if let Some(token) = bearer.map(str::trim).filter(|t| !t.is_empty()) {
        headers.insert(
            "Authorization".to_owned(),
            json!(format!("Bearer {}", token)),
        );
    }
    let header = Value::Object(headers).to_string();
    let raw = crate::http_request_sync(
        url.to_owned(),
        method.to_owned(),
        body.map(|b| b.to_string()),
        header,
    )
    .map_err(|e| ApiError {
        status: 0,
        message: format!("网络请求失败：{}", e),
    })?;
    let wrap: Value = serde_json::from_str(&raw).map_err(|e| ApiError {
        status: 0,
        message: format!("响应解析失败：{}", e),
    })?;
    let status = wrap.get("status_code").and_then(Value::as_u64).unwrap_or(0) as u16;
    let text = wrap.get("body").and_then(Value::as_str).unwrap_or("");
    let parsed: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(parsed.get("data").cloned().unwrap_or(Value::Null));
    }
    let message = parsed
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let snippet: String = text.trim().chars().take(120).collect();
            if snippet.is_empty() {
                format!("请求失败（HTTP {}）", status)
            } else {
                format!("请求失败（HTTP {}）：{}", status, snippet)
            }
        });
    Err(ApiError { status, message })
}

fn store_tokens(cfg: &mut StandaloneConfig, tokens: &Value) -> std::result::Result<(), String> {
    let access = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let refresh = tokens
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    if access.is_empty() {
        return Err("登录响应缺少访问令牌".to_owned());
    }
    cfg.access_token = access;
    cfg.refresh_token = refresh;
    Ok(())
}

fn clear_session(cfg: &mut StandaloneConfig, notice: &str) {
    cfg.access_token.clear();
    cfg.refresh_token.clear();
    cfg.device_token.clear();
    cfg.account.clear();
    cfg.phone.clear();
    cfg.api_key.clear();
    cfg.mode = "free".to_owned();
    cfg.product_id = 0;
    cfg.product_public_id.clear();
    cfg.tier_name.clear();
    cfg.max_minutes = 0;
    cfg.session_notice = notice.to_owned();
    *ACCOUNT_NAME.write().unwrap() = String::new();
    let _ = save(cfg);
}

fn refresh_access_token(cfg: &mut StandaloneConfig) -> std::result::Result<(), String> {
    if cfg.refresh_token.trim().is_empty() {
        clear_session(cfg, "登录已过期，请重新登录");
        return Err("登录已过期，请重新登录".to_owned());
    }
    let base = resolve_api(cfg);
    let result = request(
        "POST",
        &format!("{}/user/refresh", base),
        None,
        Some(json!({ "refresh_token": cfg.refresh_token })),
    );
    let data = match result {
        Ok(v) => v,
        Err(e) => {
            if e.status == 401 || e.status == 400 || e.status == 403 {
                clear_session(cfg, "登录已过期，请重新登录");
                return Err("登录已过期，请重新登录".to_owned());
            }
            return Err(e.message);
        }
    };
    let tokens = data.get("tokens").cloned().unwrap_or(Value::Null);
    store_tokens(cfg, &tokens)?;
    save(cfg).map_err(|e| format!("保存登录状态失败：{}", e))
}

fn authed_request(
    cfg: &mut StandaloneConfig,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> std::result::Result<Value, String> {
    if cfg.access_token.trim().is_empty() {
        return Err("请先登录千行账号".to_owned());
    }
    let base = resolve_api(cfg);
    let url = format!("{}{}", base, path);
    match request(method, &url, Some(cfg.access_token.as_str()), body.clone()) {
        Ok(v) => Ok(v),
        Err(e) if e.status == 401 => {
            refresh_access_token(cfg)?;
            request(method, &url, Some(cfg.access_token.as_str()), body).map_err(|e| e.message)
        }
        Err(e) => Err(e.message),
    }
}

fn device_no() -> String {
    let id = config::Config::get_id();
    let id = id.trim();
    format!(
        "qhd-{}-{}",
        std::env::consts::OS,
        if id.is_empty() { "device" } else { id }
    )
}

fn device_name() -> String {
    let name = crate::common::hostname();
    if name.trim().is_empty() {
        "QianHang Remote".to_owned()
    } else {
        name
    }
}

fn device_kind() -> i16 {
    match std::env::consts::OS {
        "android" | "ios" => 2,
        _ => 1,
    }
}

fn fetch_device_token(cfg: &mut StandaloneConfig) {
    if let Ok(data) = authed_request(cfg, "POST", "/user/remote/device-token", None) {
        let tok = data
            .get("device_token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if !tok.is_empty() {
            cfg.device_token = tok;
        }
    }
}

fn apply_login(
    cfg: &mut StandaloneConfig,
    data: &Value,
    fallback_account: &str,
    method: &str,
) -> std::result::Result<(), String> {
    let tokens = data.get("tokens").cloned().unwrap_or(Value::Null);
    store_tokens(cfg, &tokens)?;
    let user = data.get("user");
    let nickname = user
        .and_then(|u| u.get("nickname"))
        .and_then(Value::as_str)
        .or_else(|| data.get("nickname").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_owned();
    let account = user
        .and_then(|u| {
            u.get("phone")
                .and_then(Value::as_str)
                .or_else(|| u.get("email").and_then(Value::as_str))
        })
        .or_else(|| data.get("account").and_then(Value::as_str))
        .unwrap_or(fallback_account)
        .trim()
        .to_owned();
    if !fallback_account.trim().is_empty() {
        cfg.last_account = fallback_account.trim().chars().take(120).collect();
    } else if !account.is_empty() {
        cfg.last_account = account.chars().take(120).collect();
    }
    if !method.is_empty() {
        cfg.login_method = method.to_owned();
    }
    cfg.session_notice.clear();
    cfg.account = if nickname.is_empty() {
        account.clone()
    } else {
        nickname
    };
    cfg.phone = account;
    cfg.ignore_host = false;
    fetch_device_token(cfg);
    Ok(())
}

fn status_value() -> Value {
    let cfg = load().unwrap_or_default();
    let mode = host_mode().unwrap_or_else(|| {
        if cfg.mode.eq_ignore_ascii_case("paid") {
            "paid".to_owned()
        } else {
            "free".to_owned()
        }
    });
    let hosted = hosted_active();
    let live_account = account_name();
    let account = if live_account.is_empty() {
        cfg.account.clone()
    } else {
        live_account
    };
    json!({
        "logged_in": !cfg.access_token.trim().is_empty() || hosted,
        "account": account,
        "phone": cfg.phone,
        "mode": mode,
        "paid_ready": !cfg.api_key.trim().is_empty() && !cfg.product_public_id.trim().is_empty(),
        "product_id": cfg.product_id,
        "product_public_id": cfg.product_public_id,
        "tier_name": cfg.tier_name,
        "max_minutes": if cfg.max_minutes > 0 { cfg.max_minutes } else { 60 },
        "version": client_version(),
        "platform": std::env::consts::OS,
        "hosted": hosted,
        "blocked": cfg.blocked,
        "block_reason": cfg.block_reason,
        "warning": cfg.warning,
        "last_account": cfg.last_account,
        "login_method": cfg.login_method,
        "skipped_update_version": cfg.skipped_update_version,
        "skipped_update_day": cfg.skipped_update_day,
        "notice": cfg.session_notice,
        "web_base": super::WEB_BASE,
        "consumption_url": super::WEB_CONSUMPTION_URL,
        "recharge_url": super::WEB_RECHARGE_URL,
        "register_url": super::WEB_REGISTER_URL,
        "release_version": super::RELEASE_VERSION_VALUE,
    })
}

pub(super) fn remote_status() -> String {
    ok_json(status_value())
}

pub(super) fn remote_send_sms(phone: &str) -> String {
    let phone = phone.trim();
    if phone.is_empty() {
        return err_json("请输入手机号");
    }
    let cfg = load().unwrap_or_default();
    let base = resolve_api(&cfg);
    match request(
        "POST",
        &format!("{}/user/sms/send", base),
        None,
        Some(json!({ "phone": phone, "scene": "login" })),
    ) {
        Ok(_) => ok_json(json!({})),
        Err(e) => err_json(&e.message),
    }
}

pub(super) fn remote_login_sms(phone: &str, code: &str) -> String {
    let phone = phone.trim();
    let code = code.trim();
    if phone.is_empty() || code.is_empty() {
        return err_json("请输入手机号和验证码");
    }
    let mut cfg = load().unwrap_or_default();
    let base = resolve_api(&cfg);
    let body = json!({
        "phone": phone,
        "code": code,
        "device_no": device_no(),
        "device_name": device_name(),
        "device_kind": device_kind(),
    });
    match request(
        "POST",
        &format!("{}/user/sms/login", base),
        None,
        Some(body),
    ) {
        Ok(data) => {
            if let Err(e) = apply_login(&mut cfg, &data, phone, "sms") {
                return err_json(&e);
            }
            match save(&cfg) {
                Ok(_) => ok_json(status_value()),
                Err(e) => err_json(&format!("保存登录状态失败：{}", e)),
            }
        }
        Err(e) => err_json(&e.message),
    }
}

pub(super) fn remote_login_password(
    account: &str,
    password: &str,
    captcha_id: &str,
    captcha_code: &str,
) -> String {
    let account = account.trim();
    if account.is_empty() || password.is_empty() {
        return err_json("请输入账号和密码");
    }
    let mut cfg = load().unwrap_or_default();
    let base = resolve_api(&cfg);
    let body = json!({
        "account": account,
        "password": password,
        "captcha_id": captcha_id.trim(),
        "captcha_code": captcha_code.trim(),
        "device_no": device_no(),
        "device_name": device_name(),
        "device_kind": device_kind(),
    });
    match request("POST", &format!("{}/user/login", base), None, Some(body)) {
        Ok(data) => {
            if let Err(e) = apply_login(&mut cfg, &data, account, "password") {
                return err_json(&e);
            }
            match save(&cfg) {
                Ok(_) => ok_json(status_value()),
                Err(e) => err_json(&format!("保存登录状态失败：{}", e)),
            }
        }
        Err(e) => err_json(&e.message),
    }
}

pub(super) fn remote_captcha() -> String {
    let cfg = load().unwrap_or_default();
    let base = resolve_api(&cfg);
    match request("GET", &format!("{}/user/captcha", base), None, None) {
        Ok(data) => ok_json(data),
        Err(e) => err_json(&e.message),
    }
}

pub(super) fn remote_logout() -> String {
    let mut cfg = load().unwrap_or_default();
    if !cfg.access_token.trim().is_empty() {
        let base = resolve_api(&cfg);
        let _ = request(
            "POST",
            &format!("{}/user/logout", base),
            Some(cfg.access_token.as_str()),
            None,
        );
    }
    cfg.access_token.clear();
    cfg.refresh_token.clear();
    cfg.device_token.clear();
    cfg.account.clear();
    cfg.phone.clear();
    cfg.api_key.clear();
    cfg.mode = "free".to_owned();
    cfg.product_id = 0;
    cfg.product_public_id.clear();
    cfg.tier_name.clear();
    cfg.max_minutes = 0;
    cfg.session_notice.clear();
    cfg.warning = None;
    cfg.ignore_host = true;
    *ACCOUNT_NAME.write().unwrap() = String::new();
    match save(&cfg) {
        Ok(_) => ok_json(status_value()),
        Err(e) => err_json(&format!("保存失败：{}", e)),
    }
}

/// 客户端偏好（记住上次账号/登录方式、更新弹窗稍后选择），保存在同一份配置文件。
pub(super) fn remote_set_pref(key: &str, value: &str) -> String {
    let mut cfg = load().unwrap_or_default();
    let value = value.trim();
    match key {
        "last_account" => cfg.last_account = value.chars().take(120).collect(),
        "login_method" => {
            cfg.login_method = if value == "sms" { "sms" } else { "password" }.to_owned()
        }
        "skipped_update_version" => {
            cfg.skipped_update_version = value.chars().take(40).collect()
        }
        "skipped_update_day" => cfg.skipped_update_day = value.chars().take(10).collect(),
        _ => return err_json("未知的设置项"),
    }
    match save(&cfg) {
        Ok(_) => ok_json(status_value()),
        Err(e) => err_json(&format!("保存失败：{}", e)),
    }
}

pub(super) fn ignore_host() -> bool {
    load().map(|c| c.ignore_host).unwrap_or(false)
}

fn hosted_env() -> bool {
    std::env::var("QHD_REMOTE_MODE_FILE")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
        || std::env::var("QHD_REMOTE_API_KEY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
}

/// 旧桌面宿主登录态是否生效（客户端内退出登录后不再生效）。
pub(super) fn hosted_active() -> bool {
    hosted_env() && !ignore_host()
}

fn env_device_token() -> String {
    if !hosted_active() {
        return String::new();
    }
    std::env::var("QHD_REMOTE_DEVICE_TOKEN")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_default()
}

fn effective_device_token(cfg: &StandaloneConfig) -> String {
    if !cfg.access_token.trim().is_empty() || cfg.ignore_host {
        let t = cfg.device_token.trim().to_owned();
        if !t.is_empty() {
            return t;
        }
    }
    let env_tok = env_device_token();
    if !env_tok.is_empty() {
        return env_tok;
    }
    cfg.device_token.trim().to_owned()
}

/// 心跳使用的设备令牌：客户端内已登录优先用客户端账号的设备令牌，其次旧宿主注入。
pub(super) fn heartbeat_token() -> String {
    if logged_in() {
        let t = device_token();
        if !t.is_empty() {
            return t;
        }
    }
    let env_tok = env_device_token();
    if !env_tok.is_empty() {
        return env_tok;
    }
    if logged_in() {
        return device_token();
    }
    String::new()
}

pub(super) fn remote_tiers() -> String {
    let mut cfg = load().unwrap_or_default();
    if cfg.access_token.trim().is_empty() {
        // 旧桌面宿主兼容模式：用宿主注入的设备令牌读档位。
        let tok = effective_device_token(&cfg);
        if tok.is_empty() {
            return err_json("请先登录千行账号");
        }
        let base = resolve_api(&cfg);
        let url = format!("{}/user/remote/device/tiers", base);
        return match request("GET", &url, Some(&tok), None) {
            Ok(data) => {
                let items = data.get("items").cloned().unwrap_or_else(|| json!([]));
                ok_json(json!({ "items": items }))
            }
            Err(e) => err_json(&e.message),
        };
    }
    match authed_request(&mut cfg, "GET", "/user/remote/tiers", None) {
        Ok(data) => {
            let items = data.get("items").cloned().unwrap_or_else(|| json!([]));
            ok_json(json!({ "items": items }))
        }
        Err(e) => err_json(&e),
    }
}

fn key_name() -> String {
    let raw = format!(
        "千行远程-{}-{}",
        std::env::consts::OS,
        config::Config::get_id()
    );
    raw.chars().take(40).collect()
}

fn provision_key(
    cfg: &mut StandaloneConfig,
    product_id: i64,
) -> std::result::Result<String, String> {
    let name = key_name();
    let list = authed_request(
        cfg,
        "GET",
        &format!("/user/open-market/keys?product_id={}", product_id),
        None,
    )?;
    let existing = list
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find(|k| {
                k.get("name").and_then(Value::as_str) == Some(name.as_str())
                    && k.get("status").and_then(Value::as_i64).unwrap_or(0) == 1
            })
        })
        .and_then(|k| k.get("id").and_then(Value::as_i64));
    let data = if let Some(id) = existing {
        authed_request(
            cfg,
            "POST",
            &format!("/user/open-market/keys/{}/rotate", id),
            None,
        )?
    } else {
        authed_request(
            cfg,
            "POST",
            "/user/open-market/keys",
            Some(json!({ "product_id": product_id, "name": name })),
        )?
    };
    let key_id = data
        .get("key_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let secret = data
        .get("secret")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if key_id.is_empty() || secret.is_empty() {
        return Err("平台没有返回密钥".to_owned());
    }
    Ok(format!("qhdok_{}.{}", key_id, secret))
}

pub(super) fn remote_set_mode(
    mode: &str,
    product_id: i64,
    product_public_id: &str,
    tier_name: &str,
    max_minutes: i64,
) -> String {
    let mut cfg = load().unwrap_or_default();
    let mode = mode.trim().to_ascii_lowercase();
    if mode == "free" {
        cfg.mode = "free".to_owned();
        return match save(&cfg) {
            Ok(_) => ok_json(status_value()),
            Err(e) => err_json(&format!("保存失败：{}", e)),
        };
    }
    if mode != "paid" {
        return err_json("未知的连接模式");
    }
    if cfg.access_token.trim().is_empty() {
        let env_has_key = std::env::var("QHD_REMOTE_API_KEY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
            && std::env::var("QHD_REMOTE_PRODUCT")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
        if !hosted_active() || !env_has_key {
            return err_json("请先登录千行账号");
        }
        // 旧桌面宿主兼容：宿主已注入档位/密钥，客户端只保存所选档位。
        if product_public_id.trim().is_empty() {
            return err_json("请选择中继档位");
        }
        cfg.mode = "paid".to_owned();
        cfg.product_id = product_id;
        cfg.product_public_id = product_public_id.trim().to_owned();
        cfg.tier_name = tier_name.trim().to_owned();
        cfg.max_minutes = max_minutes.clamp(1, 1440);
        return match save(&cfg) {
            Ok(_) => ok_json(status_value()),
            Err(e) => err_json(&format!("保存失败：{}", e)),
        };
    }
    let public_id = product_public_id.trim();
    if product_id <= 0 || !public_id.starts_with("pa_") {
        return err_json("请选择中继档位");
    }
    let key = match provision_key(&mut cfg, product_id) {
        Ok(k) => k,
        Err(e) => return err_json(&e),
    };
    if cfg.api.trim().is_empty() {
        cfg.api = resolve_api(&cfg);
    }
    cfg.mode = "paid".to_owned();
    cfg.product_id = product_id;
    cfg.product_public_id = public_id.to_owned();
    cfg.tier_name = tier_name.trim().to_owned();
    cfg.max_minutes = max_minutes.clamp(1, 1440);
    cfg.api_key = key;
    match save(&cfg) {
        Ok(_) => ok_json(status_value()),
        Err(e) => err_json(&format!("保存失败：{}", e)),
    }
}

pub(super) fn remote_ack_warning(id: &str) -> String {
    let id = id.trim();
    let mut cfg = load().unwrap_or_default();
    let tok = effective_device_token(&cfg);
    if !tok.is_empty() && !id.is_empty() {
        let base = resolve_api(&cfg);
        let url = format!("{}/user/remote/device/warnings/{}/ack", base, id);
        let _ = request("POST", &url, Some(&tok), None);
    }
    if !id.is_empty() {
        cfg.last_warning_id = id.to_owned();
    }
    cfg.warning = None;
    match save(&cfg) {
        Ok(_) => ok_json(json!({})),
        Err(e) => err_json(&format!("保存失败：{}", e)),
    }
}

pub(super) fn remote_balance() -> String {
    let mut cfg = load().unwrap_or_default();
    let wallet = if cfg.access_token.trim().is_empty() && cfg.refresh_token.trim().is_empty() {
        let tok = effective_device_token(&cfg);
        if tok.is_empty() || !hosted_active() {
            return err_json("请先登录千行账号");
        }
        let base = resolve_api(&cfg);
        let url = format!("{}/user/remote/device/wallet", base);
        match request("GET", &url, Some(&tok), None) {
            Ok(v) => v,
            Err(e) => return err_json(&e.message),
        }
    } else {
        match authed_request(&mut cfg, "GET", "/user/wallet", None) {
            Ok(v) => v,
            Err(e) => return err_json(&e),
        }
    };
    ok_json(json!({
        "balance": wallet.get("balance").cloned().unwrap_or_else(|| json!("0")),
        "gift_balance": wallet.get("gift_balance").cloned().unwrap_or_else(|| json!("0")),
        "frozen": wallet.get("frozen").cloned().unwrap_or_else(|| json!("0")),
        "recharge_url": super::WEB_RECHARGE_URL,
        "consumption_url": super::WEB_CONSUMPTION_URL,
    }))
}
