# openSkydive v0.1.1

## 简体中文

- **免密钥本地模型。** 首次引导可以选择本地模型。Windows 可在应用内安装并启动 Ollama，按硬件推荐 Qwen 视觉模型；下载时会显示进度，可取消或重试，完成后自动选中模型。macOS 和 Linux 需要先手动安装 Ollama。
- **更简单的模型配置。** 常用服务商预设会填入推荐模型，不用记住 URL。密钥按服务商保存在系统钥匙串中；可搜索或刷新模型列表，也可手动输入。连接测试查询模型列表，不会执行推理。
- **语音控制更容易找到。** 悬浮窗和迷你模式将麦克风放在首位，显示输入音量；支持的语音服务可显示转写和操作状态。首次引导提供本地模型、云端密钥和实时语音入口，界面支持简体中文、英语、日语和韩语。
- **桌面伙伴品牌。** 应用和安装器采用 Waypoint 标志，双语 README 更新了操作演示截图。

**安装：** Windows 选 NSIS `.exe` 或 `.msi`，macOS 选 `.dmg`，Linux 选 `.deb` 或 `.AppImage`。请选择匹配系统架构的安装包。openSkydive 安装包未签名，请从项目官方 Releases 页面下载。

**已知限制：** 本地模型下载需要联网；本地模式接受文字指令，不含语音转写。语音仍需支持语音的服务商。原生窗口观察与操作仅支持 Windows，截图仅限所选窗口。发布前的 Windows 本地引导测试使用模拟 Ollama，未验证实际安装或模型推理。

## English

- **Key-free local model setup.** On Windows, onboarding can install and start Ollama, recommend a Qwen vision model based on hardware, and show download progress with cancel and retry controls. It selects the model when the download finishes. Install Ollama manually on macOS and Linux.
- **Simpler provider setup.** Presets supply recommended models without requiring most users to enter a URL. Keys are stored per provider in the OS keychain. Search or refresh the model list, or enter a model manually. The connection test checks model discovery, not inference.
- **Voice controls up front.** The floating and mini panels foreground the mic and input level; supported voice paths show transcripts and action feedback. Onboarding offers local, cloud-key, and real-time voice paths in English, Simplified Chinese, Japanese, and Korean.
- **Waypoint desktop companion brand.** The app and installers use the new mark, and the bilingual README has updated screenshots.

**Install:** Choose the installer for your platform and architecture: Windows NSIS `.exe` or `.msi`, macOS `.dmg`, or Linux `.deb` or `.AppImage`. openSkydive installers are unsigned; download from the official project Releases page.

**Known limitations:** Model downloads require internet access. The local model path accepts text commands and does not include speech transcription. Voice still requires a supported voice provider. Native window observation and control are Windows-only, and screenshots are restricted to the selected window. Pre-release Windows local setup tests used a mock Ollama service; they did not verify a real install or model inference.

[Project / 项目说明](https://github.com/gatesenman/openSkydive#readme) · [Screenshots / 演示](https://github.com/gatesenman/openSkydive#截图演示) · [Security / 安全](https://github.com/gatesenman/openSkydive/blob/v0.1.1/SECURITY.md)
