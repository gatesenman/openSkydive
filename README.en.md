# openSkydive

[简体中文](README.md) · [Releases](https://github.com/gatesenman/openSkydive/releases) · [Changelog](CHANGELOG.md) · [Privacy](PRIVACY.md) · [Security](SECURITY.md) · [MIT License](LICENSE)

**Control your computer by voice in real time.** Choose a window and click the
mic to start a Live conversation, or hold `Ctrl+Space` on Windows to give a
push-to-talk command. The panel shows the transcript and action progress,
and sensitive actions still require your approval. Inspired by Freefall;
this is an independent Rust/Tauri implementation.

<img src="docs/screenshots/voice.png" alt="Voice control in Notepad with the microphone, transcript, and action receipt" width="330">

See [the design](docs/DESIGN.md) for the product and trust boundaries.

## Quick start

Install stable Rust, Node.js 22 or later, CMake, and libclang. Set `LIBCLANG_PATH`
to the library directory if the build cannot find libclang. On Windows, install the Visual
Studio C++ Build Tools, Windows SDK, and WebView2. On macOS and Linux, see the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Native window
observation and Drive currently work only on Windows.

Download the package for your platform from [Releases](https://github.com/gatesenman/openSkydive/releases):
Windows NSIS (`.exe`) or MSI, macOS DMG, or Linux DEB or AppImage, once
published. The DMG requires macOS 10.15 or later. Tagged builds produce unsigned
installers in a draft for review.
macOS and Linux bundles do not imply native observation support. See the
[screenshot gallery](README.md#截图演示) and [v0.1.1 release notes](docs/RELEASE_NOTES_v0.1.1.md).

```sh
cargo run -p openskydive -- doctor
cargo run -p openskydive -- demo
cd desktop
npm ci
npm run build
cd ..
cargo build --locked -p openskydive-desktop --bins --features tauri/custom-protocol
```

On Windows, launch `target/debug/openskydive-desktop.exe`. Keep
`openskydive-brain.exe` beside it. Choose **Offline demo** and select a fresh
Calculator or a scratch Notepad window. Try `compute 12+30` or
`type and select hello`.

The desktop interface supports English, Simplified Chinese, Japanese, and
Korean. It follows the system language by default; choose another language in
**Settings → Language**. This preference also guides supported speech and model
providers. Windows local speech uses a matching installed voice when available,
or the system's default voice otherwise.

```powershell
cargo run -p openskydive -- windows
cargo run -p openskydive -- inspect --window WINDOW_ID
cargo run -p openskydive -- run --window WINDOW_ID --text "Inspect this window" --dry-run
cargo run -p openskydive -- bench capture --window WINDOW_ID --samples 30
cargo run -p openskydive -- bench live --samples 5
```

Use the window ID from `windows`. `inspect` prints local accessibility
metadata and bounds without images or edit values. `run` uses the offline
planner and never sends OS input. The capture benchmark reports local timings
and frame counts as JSON, not screenshots.
`bench live` runs the loopback fixture from a source checkout with Cargo and
a built frontend. It reports mock transport, media and gated-proposal timing,
not real-provider or physical microphone latency.

## Architecture and modes

The Tauri panel starts a Rust brain process for each task. An authenticated
loopback WebSocket v1 carries observations, typed actions, receipts and
binary media. Native execution and approvals stay in the desktop process.

| Mode | Behavior |
| --- | --- |
| Guide | Highlights the next step for you to perform. |
| Dry-run | Previews an operation without sending input. |
| Background | Acts through Windows UI Automation only, with approval and no pointer or keyboard fallback. |
| Drive | Runs low-risk steps automatically and asks inline before risky or unfamiliar actions. |

Drive stops after at most eight actions. A provider's completion message is
not proof that an arbitrary action had its intended effect.

- **Setup and inspection:** first-run Windows accessibility and microphone
  readiness, provider configuration, and data disclosure. The local inspector
  can circle or point to a control without sending input.
- **Local safeguards:** approval countdowns, per-app/per-action policy, and
  an action history that can re-highlight a control without replaying input.
  Continue replans supported interrupted non-Live tasks from a fresh observation.
- **Recovery and timing:** a dropped planner connection can restart, and a
  typed Live task can replan after a provider disconnect. The latency panel
  shows push-to-talk speech-to-action, action-to-next-frame, and frame-to-planner
  timing. It does not measure Live turns.
- **Capture scope:** sharing is opt-in and limited to the selected window.
  Whole-display capture, private-window masking, and all-windows app sharing
  are not supported.

## Providers and voice

| Provider | Input and replies |
| --- | --- |
| Offline demo | Local fixtures; no provider key needed. |
| OpenAI-compatible | HTTP planning, hold-to-talk transcription with partial text, and optional provider speech. |
| OpenAI Responses | HTTP planning via the Responses API. |
| Anthropic / Gemini | HTTP planning; optional local Windows speech for task summaries. |
| Gemini Computer Use | Opt-in selected-window screenshots. Grounded click, replacement text, scroll, and point-bound key chords require local confirmation. No drag. Mock-tested only. |
| OpenAI Realtime / Gemini Live | Task-scoped WebSocket, optional selected-window frames, opt-in microphone and direct PCM playback. |
| Qwen Omni (experimental) | DashScope WebSocket with optional selected-window images, opt-in 16 kHz microphone audio and gated actions. Verified against a loopback mock. |

Choose a provider in Settings to load its recommended model. Save a key if
needed, then search the provider's model list or enter a model manually.
For keyless text control, choose **Use a free local model (no key)** in setup.
On Windows, the app can install and start Ollama, then download a recommended
Qwen vision model. On macOS and Linux, install Ollama from its official site
first. Download multilingual Whisper Base (148 MB) in the **Offline voice** step
to pair on-device transcription with local Ollama planning and system spoken replies.
The model downloads need internet access; microphone audio stays on the device.
System replies use SAPI on Windows, `say` on macOS, and eSpeak NG on Linux.
Native desktop control remains Windows-only.

To run the Windows offline-voice E2E, build the debug desktop with
`tauri/custom-protocol` as shown above, then run
`scripts/windows-shortcuts-e2e.ps1 -Language en -OfflineWav path/to/en.wav`.
The WAV must contain the corresponding `spoken` phrase from
`scripts/i18n-fixtures.json` as mono 24 kHz PCM16 (repeat with `zh-CN`, `ja`,
and `ko`). The harness uses real Whisper and Notepad with a loopback planner fixture.
Only Custom and some advanced connections need a URL. Keys are stored in the OS
keychain. With a Live provider selected, click the central microphone to start
listening for a spoken instruction. If the provider detects speech interrupting a
response, playback and the current task stop; a new request starts a new
session. Completed actions are not undone. Use headphones to avoid speaker
feedback into the mic.

Live tools can find and check accessible controls, show a plain-text update
(`say`), and read current task status (`task`). They cannot delegate or queue
tasks.

For a standalone assessment, run `openskydive decide --backend openai --text "evidence"`
or use `--backend jev`. Set `OPENAI_API_KEY` or `TYPESAFE_API_KEY`, respectively.
Only the supplied text is sent; the returned probabilities never authorize an action.

A local MCP client can launch `openskydive mcp --stdio --window ID` using a
target ID from `openskydive windows`. It can read accessibility labels and geometry
from that window, but not screenshots or edit values, and cannot send input.

## Windows shortcuts and verification

| Shortcut | Effect |
| --- | --- |
| Ctrl+Shift+Space | Show or hide the panel. |
| Hold Ctrl+Space | OpenAI-compatible push-to-talk; release to submit. |
| Ctrl+Shift+Backspace or Esc twice | Stop the current task. |

From the workspace root, run `cargo test --workspace` and
`cargo run -p skydive-protocol --bin export -- --check` for Rust tests and
generated bindings.
After building the Windows NSIS release installer, run
`scripts/windows-installer-smoke.ps1` in an interactive PowerShell session
to verify silent installation, first launch and silent uninstallation.
Run `scripts/windows-e2e.ps1` in an interactive PowerShell session to open a
disposable Notepad document, launch Calculator, exercise all four modes and
both multi-step workflows with the offline planner, and launch the built app
for visual review. Use `-Profile debug` for the build above. Close any
existing Calculator windows first. No provider
credentials are needed. Select All uses UI Automation when the editor supports
it. If Windows refuses to foreground a target for mouse or keyboard fallback,
Drive stops rather than sending input to another window.

To exercise voice input without a microphone on Windows, start the loopback
fixture from the repository root:

```powershell
python scripts/windows-v5-mock.py "$HOME/openskydive-test.wav"
```

In a separate PowerShell, build and launch the debug desktop and its companion:

```powershell
cargo build -p openskydive-desktop --bins
$env:OPENSKYDIVE_TEST_WAV = "$HOME/openskydive-test.wav"
Start-Process target/debug/openskydive-desktop.exe
```

Select Custom (OpenAI-compatible), model `fixture`, and base URL
`http://127.0.0.1:8775/v1`. Select a scratch Notepad window in Drive, leave
screen sharing off, and hold the full-panel or Mini mic for three seconds.
The fixture transcribes the WAV and proposes writing `WAV verified` to
Notepad. The WAV override is available only in debug builds.
