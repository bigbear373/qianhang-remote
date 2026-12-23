//! 客户端应用内自更新（2026-12-23）。
//!
//! 从平台 `/dl/remote-client/` 读取各端 latest.json，比对新版本后在客户端内
//! 下载、校验并安装：Windows 解压 zip 覆盖安装目录并重启；macOS 挂载 DMG 替换
//! /Applications 里的应用并重启；Android 下载 APK 后交给系统安装器（由 Dart
//! 通过原生通道触发）。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use hbb_common::anyhow::{anyhow, bail, Result};
use hbb_common::config;
use hbb_common::log;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// 更新清单主地址：OSS CDN（不占服务器带宽）。旧地址保留为自动回退。
const DEFAULT_BASE: &str = "https://qhszoss.yaoshukeji.com/remote-client";
const FALLBACK_BASE: &str = "https://ai.qianhangdi.com/dl/remote-client";

static STATE: Mutex<Option<Value>> = Mutex::new(None);
static BUSY: Mutex<bool> = Mutex::new(false);

fn env_update_base() -> Option<String> {
    std::env::var("QHD_REMOTE_UPDATE_BASE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_owned())
        .filter(|v| !v.is_empty())
}

fn update_base() -> String {
    env_update_base().unwrap_or_else(|| DEFAULT_BASE.to_owned())
}

fn current_version() -> String {
    super::client_version()
}

fn manifest_path() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "/macos/latest.json"
    }
    #[cfg(target_os = "android")]
    {
        "/android/latest.json"
    }
    #[cfg(not(any(target_os = "macos", target_os = "android")))]
    {
        "/latest.json"
    }
}

fn state_init() -> Value {
    json!({
        "ok": true,
        "stage": "idle",
        "percent": 0,
        "message": "",
        "current": current_version(),
        "latest": "",
        "has_update": false,
        "url": "",
        "sha256": "",
        "size": 0,
        "path": "",
        "error": "",
    })
}

fn get_state() -> Value {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(state_init).clone()
}

fn update_state<F: FnOnce(&mut Value)>(f: F) {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let v = guard.get_or_insert_with(state_init);
    f(v);
}

fn set_stage(stage: &str, message: &str, error: &str) {
    update_state(|v| {
        v["stage"] = json!(stage);
        v["message"] = json!(message);
        v["error"] = json!(error);
    });
}

fn parse_ver(raw: &str) -> Vec<u64> {
    raw.trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

fn is_newer(latest: &str, current: &str) -> bool {
    let a = parse_ver(latest);
    let b = parse_ver(current);
    if a.is_empty() {
        return false;
    }
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

fn pick_manifest_entry(v: &Value) -> (String, String, String, u64) {
    let str_of = |m: &Value, k: &str| {
        m.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let ver = str_of(v, "version");
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut entry = v;
    #[cfg(target_os = "macos")]
    {
        if let Some(files) = v.get("files") {
            let key = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x64"
            };
            if let Some(e) = files.get(key) {
                entry = e;
            }
        }
    }
    let url = str_of(entry, "url");
    let url = if url.is_empty() {
        str_of(v, "url")
    } else {
        url
    };
    // 兼容只有安装器地址的清单：自更新退回便携包 / 安装器。
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut url = url;
    #[cfg(target_os = "windows")]
    if url.is_empty() {
        for key in ["portable_url", "installer_url"] {
            let alt = str_of(v, key);
            if !alt.is_empty() {
                url = alt;
                break;
            }
        }
    }
    let sha = str_of(entry, "sha256");
    let sha = if sha.is_empty() {
        str_of(v, "sha256")
    } else {
        sha
    };
    let size = entry
        .get("size")
        .and_then(Value::as_u64)
        .or_else(|| v.get("size").and_then(Value::as_u64))
        .unwrap_or(0);
    (ver, url, sha, size)
}

fn fetch_manifest_from(url: &str) -> Result<Value> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .build()?;
    let resp = client
        .get(url)
        .header(
            "User-Agent",
            format!("QianHangRemote/{}", current_version()),
        )
        .send()?;
    if !resp.status().is_success() {
        bail!("检查更新失败（HTTP {}）", resp.status().as_u16());
    }
    let text = resp.text()?;
    let v: Value = serde_json::from_str(&text).map_err(|e| anyhow!("更新信息解析失败：{}", e))?;
    if !v.is_object() {
        bail!("更新信息格式错误");
    }
    Ok(v)
}

fn fetch_manifest() -> Result<Value> {
    let primary = format!("{}{}", update_base(), manifest_path());
    match fetch_manifest_from(&primary) {
        Ok(v) => Ok(v),
        Err(first_err) => {
            // 环境变量显式指定地址时不再回退，便于联调/测试。
            if env_update_base().is_some() {
                return Err(first_err);
            }
            let fallback = format!("{}{}", FALLBACK_BASE, manifest_path());
            fetch_manifest_from(&fallback).map_err(|_| first_err)
        }
    }
}

pub(super) fn check_update() -> String {
    match fetch_manifest() {
        Ok(v) => {
            let (latest, url, sha, size) = pick_manifest_entry(&v);
            let cur = current_version();
            let has = !latest.is_empty() && is_newer(&latest, &cur);
            update_state(|s| {
                s["latest"] = json!(latest);
                s["has_update"] = json!(has);
                s["url"] = json!(url);
                s["sha256"] = json!(sha);
                s["size"] = json!(size);
                s["current"] = json!(cur);
                s["error"] = json!("");
                if has && s["stage"].as_str().unwrap_or("") == "idle" {
                    s["stage"] = json!("available");
                }
                if !has && s["stage"].as_str().unwrap_or("") == "available" {
                    s["stage"] = json!("idle");
                }
            });
            let mut out = get_state();
            out["ok"] = json!(true);
            out.to_string()
        }
        Err(e) => {
            let msg = e.to_string();
            update_state(|s| {
                s["error"] = json!(msg);
            });
            json!({ "ok": false, "error": msg }).to_string()
        }
    }
}

fn updates_dir() -> PathBuf {
    let dir = config::Config::path("updates");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn file_name_of_url(url: &str) -> String {
    let raw = url
        .split('?')
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("update.bin");
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() {
        "update.bin".to_owned()
    } else {
        cleaned
    }
}

fn download_file(url: &str, sha: &str, size: u64) -> Result<PathBuf> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(1800))
        .build()?;
    let mut resp = client
        .get(url)
        .header(
            "User-Agent",
            format!("QianHangRemote/{}", current_version()),
        )
        .send()?;
    if !resp.status().is_success() {
        bail!("下载失败（HTTP {}）", resp.status().as_u16());
    }
    let total = resp.content_length().unwrap_or(size);
    let dir = updates_dir();
    let dest = dir.join(file_name_of_url(url));
    let tmp = dest.with_extension("part");
    if tmp.exists() {
        let _ = std::fs::remove_file(&tmp);
    }
    let mut file = std::fs::File::create(&tmp)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        let pct = if total > 0 {
            ((done.min(total) * 100) / total) as u32
        } else {
            0
        };
        update_state(|s| {
            s["percent"] = json!(pct.min(100));
            s["message"] = json!(format!("正在下载更新… {}%", pct.min(100)));
        });
    }
    file.flush()?;
    drop(file);
    if size > 0 && done != size {
        let _ = std::fs::remove_file(&tmp);
        bail!("安装包大小校验失败（期望 {}，实际 {}）", size, done);
    }
    if !sha.is_empty() {
        let got = hex::encode(hasher.finalize());
        if !got.eq_ignore_ascii_case(sha) {
            let _ = std::fs::remove_file(&tmp);
            bail!("安装包校验失败，请稍后重试");
        }
    }
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

pub(super) fn start_download() -> String {
    {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if *busy {
            return json!({ "ok": true, "stage": get_state()["stage"] }).to_string();
        }
        *busy = true;
    }
    let st = get_state();
    let url = st["url"].as_str().unwrap_or("").trim().to_owned();
    let sha = st["sha256"].as_str().unwrap_or("").trim().to_owned();
    let size = st["size"].as_u64().unwrap_or(0);
    set_stage("downloading", "正在准备下载…", "");
    update_state(|s| {
        s["percent"] = json!(0);
    });
    std::thread::spawn(move || {
        let result = if url.is_empty() {
            Err(anyhow!("没有可用的更新地址"))
        } else {
            download_file(&url, &sha, size)
        };
        match result {
            Ok(path) => {
                let path_s = path.to_string_lossy().to_string();
                update_state(|s| {
                    s["path"] = json!(path_s);
                    s["percent"] = json!(100);
                    s["stage"] = json!("ready");
                    s["message"] = json!("下载完成");
                    s["error"] = json!("");
                });
            }
            Err(e) => {
                log::warn!("remote update download failed: {}", e);
                set_stage("error", "", &format!("下载更新失败：{}", e));
            }
        }
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        *busy = false;
    });
    json!({ "ok": true, "stage": "downloading" }).to_string()
}

#[cfg(target_os = "windows")]
fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn install_windows(pkg: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow!("无法确定安装目录"))?
        .to_path_buf();
    let pid = std::process::id();
    let is_installer = pkg
        .extension()
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    let stage = pkg.with_extension("extracted");
    let script_path = std::env::temp_dir().join(format!("qhd_remote_update_{}.ps1", pid));
    let script = if is_installer {
        // 安装器（NSIS）静默覆盖安装到当前目录；安装器内会清理旧 rustdesk.exe 并启动新程序。
        format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
try {{ Wait-Process -Id {pid} -Timeout 20 }} catch {{}}
Start-Sleep -Milliseconds 800
$pkg = '{pkg}'
$dest = '{dest}'
Start-Process -FilePath $pkg -ArgumentList '/S', "/D=$dest" -Wait
$newExe = Join-Path $dest 'QianHangRemote.exe'
if (Test-Path $newExe) {{
  Start-Process -FilePath $newExe
}} else {{
  $oldExe = Join-Path $dest 'rustdesk.exe'
  if (Test-Path $oldExe) {{ Start-Process -FilePath $oldExe }}
}}
"#,
            pid = pid,
            pkg = ps_quote(&pkg.to_string_lossy()),
            dest = ps_quote(&dir.to_string_lossy()),
        )
    } else {
        format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
try {{ Wait-Process -Id {pid} -Timeout 20 }} catch {{}}
Start-Sleep -Milliseconds 800
$zip = '{zip}'
$dest = '{dest}'
$stage = '{stage}'
if (Test-Path $stage) {{ Remove-Item -Recurse -Force $stage }}
Expand-Archive -LiteralPath $zip -DestinationPath $stage -Force
if (-not (Test-Path $stage)) {{ exit 1 }}
robocopy $stage $dest /E /IS /IT /NFL /NDL /NJH /NJS /NP | Out-Null
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
$newExe = Join-Path $dest 'QianHangRemote.exe'
$oldExe = Join-Path $dest 'rustdesk.exe'
if (Test-Path $newExe) {{
  Remove-Item -Force $oldExe -ErrorAction SilentlyContinue
  Start-Process -FilePath $newExe
}} elseif (Test-Path $oldExe) {{
  Start-Process -FilePath $oldExe
}}
"#,
            pid = pid,
            zip = ps_quote(&pkg.to_string_lossy()),
            dest = ps_quote(&dir.to_string_lossy()),
            stage = ps_quote(&stage.to_string_lossy()),
        )
    };
    std::fs::write(&script_path, script)?;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path)
    .creation_flags(0x0800_0000 | 0x0000_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    cmd.spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_macos(dmg: &Path) -> Result<()> {
    let pid = std::process::id();
    let script_path = std::env::temp_dir().join(format!("qhd_remote_update_{}.sh", pid));
    let script = format!(
        r#"#!/bin/bash
for i in $(seq 1 40); do
  kill -0 {pid} 2>/dev/null || break
  sleep 0.3
done
sleep 0.5
DMG='{dmg}'
MNT="$(mktemp -d)"
hdiutil attach -nobrowse -noautoopen -mountpoint "$MNT" "$DMG" >/dev/null 2>&1 || exit 1
APP="$(find "$MNT" -maxdepth 1 -name '*.app' | head -n 1)"
DEST=""
if [ -n "$APP" ]; then
  NAME="$(basename "$APP")"
  if [ -w /Applications ]; then
    DEST="/Applications/$NAME"
    rm -rf "$DEST" && ditto "$APP" "$DEST"
  else
    mkdir -p "$HOME/Applications"
    DEST="$HOME/Applications/$NAME"
    rm -rf "$DEST" && ditto "$APP" "$DEST"
  fi
fi
hdiutil detach "$MNT" -quiet >/dev/null 2>&1
if [ -n "$DEST" ]; then
  open "$DEST"
fi
"#,
        pid = pid,
        dmg = dmg.to_string_lossy().replace('\'', "'\\''"),
    );
    std::fs::write(&script_path, script)?;
    let mut cmd = std::process::Command::new("/bin/bash");
    cmd.arg(&script_path);
    cmd.spawn()?;
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(super) fn start_install() -> String {
    let st = get_state();
    let path = st["path"].as_str().unwrap_or("").trim().to_owned();
    if path.is_empty() {
        let msg = "请先下载更新包";
        set_stage("error", "", msg);
        return json!({ "ok": false, "error": msg }).to_string();
    }
    let p = PathBuf::from(&path);
    if !p.exists() {
        let msg = "更新包不存在，请重新下载";
        set_stage("error", "", msg);
        return json!({ "ok": false, "error": msg }).to_string();
    }
    set_stage("installing", "正在安装更新…", "");
    #[cfg(target_os = "windows")]
    let res = install_windows(&p);
    #[cfg(target_os = "macos")]
    let res = install_macos(&p);
    match res {
        Ok(()) => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                std::process::exit(0);
            });
            json!({ "ok": true, "stage": "installing", "path": path }).to_string()
        }
        Err(e) => {
            let msg = format!("启动安装失败：{}", e);
            set_stage("error", "", &msg);
            json!({ "ok": false, "error": msg }).to_string()
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(super) fn start_install() -> String {
    let st = get_state();
    let path = st["path"].as_str().unwrap_or("").trim().to_owned();
    if path.is_empty() {
        let msg = "请先下载更新包";
        set_stage("error", "", msg);
        return json!({ "ok": false, "error": msg }).to_string();
    }
    json!({ "ok": true, "stage": "ready", "path": path }).to_string()
}

pub(super) fn status() -> String {
    get_state().to_string()
}

pub(super) fn quit_app() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(400));
        std::process::exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("1.2.0", "1.1.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(!is_newer("1.2.0", "1.2.0"));
        assert!(!is_newer("1.1.0", "1.2.0"));
        assert!(is_newer("1.2.1", "1.2"));
    }
}
