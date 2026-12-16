# openSkydive

[![CI](https://github.com/gatesenman/openSkydive/actions/workflows/ci.yml/badge.svg)](https://github.com/gatesenman/openSkydive/actions/workflows/ci.yml)
[![Releases](https://img.shields.io/github/v/release/gatesenman/openSkydive)](https://github.com/gatesenman/openSkydive/releases)
[![MIT License](https://img.shields.io/badge/License-MIT-8667C7)](LICENSE)

**实时语音控制电脑。** 选中一个窗口，点麦克风开始 Live 对话，或按住 Windows 的 `Ctrl+Space` 说出指令。悬浮窗显示听到的内容和正在执行的步骤；关键操作仍由你批准。

[English](README.en.md) · [下载安装](https://github.com/gatesenman/openSkydive/releases) · [更新日志](CHANGELOG.md) · [v0.1.2 发布说明](docs/RELEASE_NOTES_v0.1.2.md)

<a name="截图演示"></a>

## 功能说明

用语音操控所选窗口，在同一个悬浮界面查看转写、跟进操作并确认关键步骤。

<img src="docs/screenshots/voice.png" alt="麦克风、语音转写和操作记录" width="330">

**实时语音控制：** 说出指令，查看语音转写和当前窗口的操作进度。

| 悬浮助手 | 审批与倒计时 | 首次引导 |
| :---: | :---: | :---: |
| <img src="docs/screenshots/floating.png" alt="悬浮聊天窗口" width="230"> | <img src="docs/screenshots/approval.png" alt="操作审批与有效期倒计时" width="230"> | <img src="docs/screenshots/onboarding.png" alt="首次设置与权限引导" width="230"> |
| 在一个窗口里查看对话和任务进度。 | 批准前查看目标、操作内容和剩余时间。 | 按步骤选择语音或模型，并设置权限。 |
| **设置与语言** | **操作历史（只高亮回放）** | **延迟面板** |
| <img src="docs/screenshots/settings.png" alt="语言切换和权限设置" width="230"> | <img src="docs/screenshots/history.png" alt="本地操作回执和回放按钮" width="230"> | <img src="docs/screenshots/latency.png" alt="本地延迟面板" width="230"> |
| 配置模型服务商、权限和界面语言。 | 查阅本地操作回执；回放只高亮，不重复执行。 | 查看语音到操作、操作到下一帧等耗时。 |
| **安全策略** | **窗口检查器** | **迷你模式** |
| <img src="docs/screenshots/policy.png" alt="按应用和操作配置的安全规则" width="230"> | <img src="docs/screenshots/inspector.png" alt="当前窗口的可访问控件列表" width="230"> | <img src="docs/screenshots/mini.png" alt="桌面迷你助手" width="230"> |
| 按应用和操作类型配置询问、允许或拒绝。 | 查看所选窗口的可访问控件，并高亮定位。 | 将助手收成小窗口，保留麦克风和音量反馈。 |

**多语言界面：** 设置中可切换 [简体中文](docs/screenshots/i18n-zh-CN.png)、[English](docs/screenshots/floating.png)、[日本語](docs/screenshots/i18n-ja.png) 和 [한국어](docs/screenshots/i18n-ko.png)。

## 安装与上手

到 [GitHub Releases](https://github.com/gatesenman/openSkydive/releases) 下载已发布的对应平台安装包。如果还没有公开资产，可从源码构建。

| 平台 | 安装方式 |
| --- | --- |
| Windows | 运行 NSIS `*-setup.exe` 或双击 `.msi`（二选一，需要 WebView2）。 |
| macOS | 需要 macOS 10.15 或更新版本。打开 `.dmg`，将应用拖入 Applications。 |
| Linux | Debian/Ubuntu 可用 `sudo apt install ./包名.deb`；AppImage 可执行 `chmod +x ./包名.AppImage` 后运行。 |

安装包未签名，Windows 或 macOS 可能显示系统警告。请从项目发布页下载并核对来源，不要关闭系统防护。

1. 启动 openSkydive，完成首次引导或选择稍后设置。
2. 使用**离线演示**，选择一个记事本测试窗口或计算器，不需要 API 密钥。
3. 试试「显示窗口」或 `compute 12+30`。先用**引导**或**试运行**看清目标，再切换到**后台**或**执行**。
4. 需要换语言时，打开**设置 → 语言**。支持简体中文、英语、日语和韩语，默认跟随系统。

### 从源码构建

准备稳定版 Rust、Node.js 24（与 CI 一致）、CMake、libclang 和 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)。Windows 需要 Visual Studio C++ Build Tools、Windows SDK 和 WebView2。如果构建找不到 libclang，请把 `LIBCLANG_PATH` 指向它所在的目录。

```sh
git clone https://github.com/gatesenman/openSkydive.git
cd openSkydive/desktop
npm ci
npm run build
cd ..
cargo build --locked -p openskydive-desktop --bins --features tauri/custom-protocol
```

Windows 下启动 `target/debug/openskydive-desktop.exe`，保留同目录的 `openskydive-brain.exe`。

## 工作模式

| 模式 | 行为 |
| --- | --- |
| 引导 | 高亮下一步，由你手动操作。 |
| 试运行 | 预览拟执行的操作，不发送输入。 |
| 后台 | 每步先审批，仅用 Windows UI Automation，不回退到键鼠。 |
| 执行 | 自动处理低风险步骤；高风险或陌生操作仍需本地审批。 |

可以按应用和操作类型设置始终询问、自动或禁止；规则不会绕过原生审批。历史记录保存在本地，回放只高亮目标，不会重新执行。支持从新观察继续被中断的非 Live 任务。

## 平台支持

| 功能 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 悬浮窗 | 提供 | 提供 | 提供 |
| 语音 / 离线语音控制 | 支持 Live 服务商和本地 Whisper（需下载模型） | 桌面语音控制暂不可用 | 桌面语音控制暂不可用 |
| 原生窗口读写与桌面操作 | 支持选定窗口 | 暂不支持 | 暂不支持 |
| 全局快捷键 | 支持 | 暂不支持 | 暂不支持 |
| 安装包格式 | NSIS `.exe`、`.msi` | `.dmg`（10.15 或更新版本） | `.deb`、`.AppImage` |

语音控制需要先选定目标窗口。macOS 和 Linux 的安装包包含悬浮界面，但目前无法选择原生目标窗口。

## 模型、语音与快捷键

在设置中选择提供商，应用会填入推荐模型。按需保存 API 密钥后，可搜索服务商返回的模型列表，或手动输入模型名称。只有自定义接口和部分高级连接选项需要填写地址。密钥保存在操作系统钥匙串中。

首次引导也可以选 **使用免费本地模型（无需密钥）**。Windows 可从应用内安装并启动 Ollama，再下载推荐的 Qwen 视觉模型；macOS、Linux 先从 Ollama 官网安装。在引导的 **离线语音** 一步下载多语言 Whisper Base（148 MB）后，麦克风音频在本机转写，Ollama 规划，系统语音朗读，不需要云端密钥。下载模型需要联网。Windows 使用 SAPI，macOS 使用系统朗读，Linux 需安装 eSpeak NG；原生桌面操作仍仅支持 Windows。

| 提供商 | 能力 |
| --- | --- |
| 离线演示 | 本地演示，无需密钥。 |
| OpenAI 兼容接口 | HTTP 规划、按住说话转写、可选服务商朗读。 |
| OpenAI Responses、Anthropic、Gemini | HTTP 规划；Windows 可选本地朗读。 |
| Gemini Computer Use | 需授权共享所选窗口截图；支持点击、替换文本、滚动和指定位置的组合键，不支持拖放。 |
| OpenAI Realtime、Gemini Live、Qwen Omni（实验） | 单任务 Live 会话，可分别启用所选窗口画面和麦克风。 |

| Windows 快捷键 | 行为 |
| --- | --- |
| `Ctrl+Shift+Space` | 显示或隐藏悬浮窗。 |
| 按住 `Ctrl+Space` | OpenAI 兼容语音输入；松开提交。 |
| `Ctrl+Shift+Backspace` 或连按两次 `Esc` | 停止当前任务；不会撤销已经发生的操作。 |

## 技术架构

```mermaid
flowchart LR
    UI["React / Tauri 悬浮窗"] --> Gate["Rust 本地安全门 · 审批"]
    UI <-->|"带认证的回环 WebSocket · 指令 / 二进制媒体"| Brain["独立 Rust Brain 进程"]
    Brain <-->|"按配置连接"| Provider["离线规划器 / 模型提供商"]
    Gate <-->|"新鲜观察 / 受控输入"| Target["用户选定的 Windows 窗口"]
```

模型只能提出操作。桌面端校验窗口、控件、时效、工作模式和审批，再决定是否执行。见[技术设计](docs/DESIGN.md)、[隐私说明](PRIVACY.md)和[安全政策](SECURITY.md)。

### 当前限制

- 截图共享默认关闭，且仅限用户选定的一个窗口。不支持全屏捕获、多窗口应用共享或自动遮罩私密窗口。
- Windows 自动化与四语种文字、模拟语音链路已测试。不能据此推断真实云服务、硬件麦克风或所有平台已经验证。
- Live 不支持任务委派；断线后只对支持的文字任务重新规划，不恢复完整语音会话。MCP 目前是本地只读检查，不支持出站工具执行。
- 本地延迟面板不包含 Live 全链路数据。不要把回环模拟基准当作真实响应速度。

## 参与开发

欢迎提交 Issue 或 Pull Request。请注明平台、版本、复现步骤，不要附带 API 密钥、私密截图或用户数据。提交前可运行：

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo run --locked -p skydive-protocol --bin export -- --check
cd desktop
npm test
npm run build
```

[英文使用与 CLI 说明](README.en.md) · [品牌素材](docs/brand/README.md) · [MIT 许可证](LICENSE)
