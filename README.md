# openSkydive

A desktop guide that shows the next step in a window you choose. Guide teaches,
Dry-run previews, and Drive can carry out narrowly scoped actions, asking first
when the action is risky.
Inspired by Freefall; this is an independent implementation.

See [the design](docs/DESIGN.md) for the product and trust boundaries.

## Run from source

Install stable Rust and Node.js 22 or later. On Windows, install the Visual
Studio C++ Build Tools, Windows SDK, and WebView2. On macOS and Linux, see the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Native window
observation and Drive currently work only on Windows.

```sh
cargo run -p openskydive -- doctor
cargo run -p openskydive -- demo
cargo build -p openskydive-desktop --bin openskydive-brain
cd desktop
npm ci
npm run tauri dev
```

To test or build without the dev server, first run `npm run build` in
`desktop` for the WebView assets. From the workspace root, run
`cargo test --workspace` and
`cargo run -p skydive-protocol --bin export -- --check` for generated bindings.

To run the Windows debug app, run `cargo build -p openskydive-desktop` after
building the WebView assets. Keep `openskydive-brain.exe` beside
`openskydive-desktop.exe`. The app starts the brain on demand and exchanges
observations, planner actions and receipts over an authenticated loopback
WebSocket v1. Native execution and approvals stay in the desktop process.
Run `scripts/windows-e2e.ps1` in an interactive PowerShell session to open a
disposable Notepad document, launch Calculator, exercise all four modes and
both multi-step workflows with the offline planner, and launch the built app
for visual review. Close any existing Calculator windows first. No provider
credentials are needed. Select All uses UI Automation when the editor supports
it. If Windows refuses to foreground a target for mouse or keyboard fallback,
Drive stops rather than sending input to another window.

Try `compute 12+30` in a fresh Calculator window or `type and select hello`
in a disposable Notepad document. Drive runs low-risk actions automatically
and asks inline before a risky or unfamiliar action. It stops after at most eight
actions. The planner's completion message does not prove that an arbitrary
action had its intended effect.

Windows shortcuts: **Ctrl+Shift+Space** shows or hides the panel,
**Ctrl+Space** holds the microphone with an OpenAI-compatible provider, and
**Ctrl+Shift+Backspace** or **Escape twice** stops the task.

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

Select OpenAI-compatible, model `fixture`, and base URL
`http://127.0.0.1:8775/v1`. Select a scratch Notepad window in Drive, leave
screen sharing off, and hold the full-panel or Mini mic for three seconds.
The fixture transcribes the WAV and proposes writing `WAV verified` to
Notepad. The WAV override is available only in debug builds.
