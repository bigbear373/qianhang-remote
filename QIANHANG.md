# 千行远程客户端（RustDesk fork）

本仓库是千行数智「千行远程」客户端，基于 RustDesk（AGPL-3.0）fork。
上游：`rustdesk/rustdesk`，fork 基线见 `git log -1 --format=%H` 首次提交前的上游 commit。

## 品牌

已改：

- 应用显示名：`千行远程`（`src/qianhang.rs` 的 `APP_NAME`，在 `load_custom_client` 之后应用）。
- Windows 文件属性：`flutter/windows/runner/Runner.rc` 的 CompanyName / FileDescription / ProductName。
- Flutter 包描述：`flutter/pubspec.yaml`。

待替换（需要设计素材）：

| 平台 | 文件 |
|---|---|
| Windows 安装器/托盘 | `res/icon.ico`、`res/icon.png`、`flutter/windows/runner/resources/app_icon.ico` |
| macOS | `res/mac-icon.png`、`res/mac-tray-dark-x2.png`、`res/mac-tray-light-x2.png` |
| Linux | `res/logo.svg`、`res/logo-header.svg`、`res/128x128.png` 等 |
| Android/iOS | `flutter/android/app/src/main/res/mipmap-*`、`flutter/ios/Runner/Assets.xcassets` |

替换后保留上游版权与 AGPL 声明；不要使用 RustDesk 名称/Logo 作为商业品牌。

## 默认服务器（构建期注入）

`src/qianhang.rs` 通过 `option_env!` 读取，未设置则不写默认值：

```bash
QHD_REMOTE_SERVER=hbbs.example.com
QHD_RELAY_SERVER=relay.example.com:21117
QHD_REMOTE_KEY=<hbbs 公钥>
QHD_API_SERVER=https://ai.qianhangdi.com
```

默认值写入 `DEFAULT_SETTINGS`，优先级低于用户已保存配置；后续可改为
`OVERWRITE_SETTINGS` 锁定服务器，防止用户绕过中继计费。

## 中继计费（待接入）

v1 已接客户端上报（hbbr 用原版，网关 `QHD1` 留到 v2）：

1. 连接前调 `relay.prepare`（`qhdok_` 密钥 + `pa_` 商品 ID），冻结预授权；
2. 直连成功调 `relay.cancel`，释放预授权；
3. 走中继调 `relay.activate` 开始计时，active 期间每 30 秒 `relay.status` 心跳续预授权；
4. 断开/关闭窗口调 `relay.stop`，按客户端上报时长结算。

客户端启动时优先读 **exe 同目录 `qianhang.json`**（应用包 `client/` 带一份，构建一次即可换环境）：

```json
{
  "server": "hbbs.example.com",
  "relay": "relay.example.com:21117",
  "key": "<hbbs 公钥>",
  "api": "https://ai.qianhangdi.com"
}
```

配置项（桌面宿主拉起客户端时用环境变量注入，密钥不落盘）：

```text
QHD_REMOTE_API         平台 API
QHD_REMOTE_PRODUCT     当前档位开放商品 pa_ ID
QHD_REMOTE_API_KEY     用户 qhdok_ 密钥
QHD_REMOTE_MAX_MINUTES 单会话最大分钟数
```

也可手动写配置文件（兜底）：

- Windows：`%APPDATA%\千行远程\千行远程2.toml`
- Linux：`~/.config/千行远程/千行远程2.toml`
- macOS：`~/Library/Application Support/千行远程/千行远程2.toml`


```toml
qhd-remote-api = "https://ai.qianhangdi.com"
qhd-remote-product = "pa_..."   # 当前档位开放商品 ID
qhd-remote-key = "qhdok_..."    # 用户密钥
qhd-remote-max-minutes = "60"
```

未配置 `qhd-remote-product`/`qhd-remote-key` 时 broker 关闭，保持上游直连/中继行为。
v1 的 `relay.stop` 依赖客户端上报时长；v2 接网关后改为服务端权威计量。
网关 POC 在平台仓库 `backend/cmd/remote-gateway`。

## 构建

按上游文档准备 Rust/Flutter/vcpkg/LLVM 后：

```bash
cargo build --release --features flutter
cd flutter && flutter build windows --release
```

构建网络：`rust-webm` 的 `src/sys/libwebm` 子模块默认从
`chromium.googlesource.com` 拉取；国内网络不通时改用 GitHub 镜像：

```bash
# 找到 cargo 的 rust-webm checkout（通常在 ~/.cargo/git/checkouts/rust-webm-*/<commit>）
find ~/.cargo/git/checkouts -maxdepth 2 -type d -name 'rust-webm-*'
cd <上面的 checkout>/<commit>
git config submodule.src/sys/libwebm.url https://github.com/webmproject/libwebm
git submodule update --init src/sys/libwebm
```

Windows 安装器与签名由平台发布脚本负责；本仓库不存放平台私钥。

## AGPL

- 本仓库整体按 AGPL-3.0 发布（见 `LICENCE`）。
- 分发编译产物时必须向接收者提供对应源码；版本 tag 与安装包一一对应。
- 保留上游版权声明；修改部分同样按 AGPL-3.0 授权。
