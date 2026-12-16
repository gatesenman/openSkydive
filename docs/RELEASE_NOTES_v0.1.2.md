# openSkydive v0.1.2

## 简体中文

- **无需云端密钥的离线语音。** 使用 Ollama 时，麦克风音频由本机的多语言 Whisper Base 转写，Ollama 负责规划。没有配置语音服务商时，麦克风也可使用本地转写；规划是否联网仍取决于所选的模型服务商。转写使用应用语言，支持简体中文、英语、日语和韩语，说话过程中可显示部分转写。
- **新增「离线语音」引导。** 本地模型设置完成后，可一键下载约 148 MB 的 Whisper Base。下载显示进度、支持取消，并在验证官方模型的 SHA-256 后写入应用数据目录。首次下载模型需要联网。
- **系统朗读与语音打断。** 离线路径使用 Windows SAPI、macOS `say` 或 Linux eSpeak NG 朗读回复；开始聆听后检测到用户说话会停止当前朗读。Linux 需要安装 eSpeak NG。

**安装：** 从[官方发布页](https://github.com/gatesenman/openSkydive/releases)选择匹配系统架构的安装包：Windows NSIS `.exe` 或 `.msi`、macOS `.dmg`、Linux `.deb` 或 `.AppImage`。安装包未签名。macOS 安装包要求 **macOS 10.15 或更新版本**。

**验证与限制：** 原生窗口观察及操作仍仅支持 Windows。四种语言的 WAV 测试通过真实 Whisper Base 转写，使用本地模拟规划器完成记事本写入验证；没有实测实体麦克风、真实 Ollama 推理或可听见的朗读与打断。

## English

- **Offline voice without a cloud key.** With Ollama selected, multilingual Whisper Base transcribes microphone audio locally and Ollama plans the task. The mic also uses local transcription when no voice provider is configured; planning may still use the network if you select a cloud model. Transcription follows the app language (English, Simplified Chinese, Japanese, or Korean) and can show partial text as you speak.
- **Offline voice onboarding.** The local-model setup path offers a one-click download of the roughly 148 MB Whisper Base model, with progress and cancellation. The app verifies the official model's SHA-256 before installing it in app data. Initial model downloads require internet access.
- **System speech and barge-in.** Offline replies use Windows SAPI, macOS `say`, or Linux eSpeak NG. Once listening starts, detected speech interrupts playback. Install eSpeak NG separately on Linux.

**Install:** Choose an unsigned installer for your platform and architecture from the [official Releases page](https://github.com/gatesenman/openSkydive/releases): Windows NSIS `.exe` or `.msi`, macOS `.dmg`, or Linux `.deb` or `.AppImage`. The DMG requires **macOS 10.15 or later**.

**Verification and limits:** Native window observation and control remain Windows-only. All four WAV fixtures were transcribed by real Whisper Base and verified as Notepad writes with a local mock planner. Physical microphones, real Ollama inference, audible playback, and barge-in were not verified end to end.

[Project / 项目说明](https://github.com/gatesenman/openSkydive#readme) · [Features / 功能说明](https://github.com/gatesenman/openSkydive#功能说明) · [Security / 安全](https://github.com/gatesenman/openSkydive/blob/v0.1.2/SECURITY.md)
