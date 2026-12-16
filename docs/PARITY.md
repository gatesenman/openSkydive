# Freefall parity audit

Reference: [Freefall at `98e1c32`](https://github.com/walidboulanouar/freefall/tree/98e1c3279f3461b33b78219e845ab64a439cf6e6).
This is a code and documentation comparison, not an API compatibility claim or
an audit of proprietary OpenAI Skydive. **Aligned** means the named feature
exists with substantially equivalent intent, not that the implementation,
formats, or supported platforms are identical. **Partial** means an important
behavior differs or the reference ships it on a surface we don't cover.
**Missing** means no corresponding feature was found. Freefall experimental
and roadmap items are identified as such.

Current matrix: 19 aligned, 49 partial, 3 missing.

Reference paths under `src/freefall/` below are abbreviated as `ff/`;
`Core`, `Client`, and `App` denote the corresponding Swift modules under
`app/Sources/Freefall*`. openSkydive paths under `desktop/src-tauri/src/`
are abbreviated as `native/`. The audit includes alternate command-line and
client implementations; it does not assume Python CLI capabilities are
exposed in the macOS app or that the Rust reference clients have GUI parity.

## Desktop, execution, and safety

| Capability | Status | Freefall → openSkydive |
| --- | --- | --- |
| Floating assistant / tray entry | Aligned | `App/PopoverView.swift`, `App/main.swift` → `desktop/src/workspace.tsx`, `desktop/src/floating.ts`, `native/main.rs`: menu-bar popover vs floating panel and tray. |
| Guide | Partial | `Client/ClientSession.swift`, `Core/Commands.swift` → `crates/brain/src/lib.rs`, `desktop/src/main.tsx`: preview and fly to target, no acting; lacks narrated explanation and ink grammar. |
| Dry-run | Aligned | `ff/act/executor.py`, `Client/Executor.swift` → `crates/brain/src/lib.rs`: plans without posting input; developer CLI demo also dry-runs. |
| Background | Partial | `Client/Executor.swift`, `Client/AX.swift` → `crates/platform/src/windows.rs`: target-local UIA only, no process-targeted input fallback, and approval for each step. Windows E2E checks foreground and pointer stay unchanged. |
| Drive | Partial | `Client/Executor.swift`, `App/SettingsView.swift` → `crates/platform/src/windows.rs`, `crates/brain/src/lib.rs`: verified target, UIA preferred then input fallback, conservative automatic actions; no separate Drive settings opt-in. |
| Local enforcement, freshness, and receipts | Aligned | `ff/safety/gate.py`, `Core/Safety.swift`, `Core/ElementTable.swift` → `crates/brain/src/{lib,session}.rs`, `crates/platform/src/windows.rs`: model output cannot grant permission; validate observation, mode, target and expiry, then re-observe. |
| Confirm sends/deletes/payments and other risky actions | Aligned | `ff/safety/gate.py`, `Client/ClientSession.swift` → `crates/brain/src/lib.rs`, `desktop/src/conversation.tsx`: inline confirm/reject, narrower auto-execute allowlist. Credentials remain blocked; no attempt to match less restrictive paths. |
| Confirmation countdown pill | Partial | `Client/UI/BuddyViews.swift` → `desktop/src/conversation.tsx` shows an inline countdown backed by native expiry; Windows UI Automation verifies expiry disables Approve without applying the action. No floating Cancel/Now pill. |
| Password redaction and input guard | Aligned | `ff/redact.py`, `Client/Elements.swift` → `crates/platform/src/windows.rs`: excludes protected fields from text observation and checks live target before executing. Does not scrub text embedded in shared screen pixels. |
| Emergency double Esc and stop | Aligned | `ff/safety/killswitch.py`, `Client/InputTap.swift` → `native/main.rs`, `scripts/windows-shortcuts-e2e.ps1`: verified with actual OS keyboard events; different timing window, plus Ctrl+Shift+Backspace. |
| Human mouse / keyboard takeover | Partial | `ff/act/interrupt{,_win}.py`, `Client/InputTap.swift`, `Client/ClientSession.swift` → `native/{input_takeover,main}.rs`: Windows cancels active Dry-run/Drive work on physical input outside the panel, ignoring OS-marked injected events. Not a resumable pause or verified on physical devices. |
| Hold-to-talk shortcut and release | Aligned | `Client/InputTap.swift`, `Client/Audio.swift` → `native/main.rs`, `desktop/src/voice.ts`: Ctrl+Space, tested through WAV → STT → Notepad. |
| Companion flight, target border, intent bubble | Partial | `Client/UI/{Overlay,Flight,BuddyViews}.swift` → `desktop/src/main.tsx`, `desktop/src/style.css`, `native/main.rs`: click-through flight and arrival-gated action exist; latest visual check did not conclusively capture movement. |
| Companion state machine, pointer follow, audio rings, trail, pause/error/done animation | Partial | `Client/UI/{BuddyModel,BuddyViews}.swift` → status dot, task cards and Mini status; not the complete reference states/animations. |
| Draw, circle, arrow, clear / inspect detail | Partial | `Core/Commands.swift`, `Client/UI/Overlay.swift`, `ff/commands.py` → the panel's selected-window inspector and CLI `inspect --window` show local accessibility hierarchy metadata and bounds without images or edit values. The inspector can circle or point to one freshly observed control in the click-through overlay and clear that annotation. No freehand drawing or provider-driven ink. |
| Task book, activation, notes, history | Partial | `ff/tasks/`, `App/{HistoryView,AppState}.swift` → local action-receipt history with read-only control re-highlight, plus in-memory Continue for a safely interrupted non-Live task. No managed task book, persistent task checkpoints, or notes. |
| Onboarding wizard and permission remediation | Partial | `App/OnboardingView.swift`, `Client/PermissionAdvance.swift` → four-step first-run wizard for permissions and target selection, provider/key, data disclosure, and a local no-input accessibility test. Includes default microphone diagnostics and a Windows privacy link; no provider connection test, active microphone permission probe, or other platforms' remediation links. |
| App share and curated screenshots | Missing | `App/{ShareView,Shots}.swift` → troubleshooting evidence scripts only. |
| Local credential storage | Aligned | `Client/{KeychainWrite,KeychainDraft,BrainProcess}.swift` → `native/{lib,main}.rs`: OS keychain via Rust keyring, no key in control wire; child looks it up. |
| Config / provider selection | Partial | `ff/config.py`, `App/SettingsView.swift` → desktop presets with OpenRouter first, recommended defaults, per-provider OS keychain status, a local brain handshake check, searchable model discovery, custom/manual fallback and a separate catalog-based connection test. The desktop launches a fresh brain per task rather than keeping a persistent configured daemon; no Codex planner, equivalent TOML + environment precedence, or independent planner/decider/STT/Live defaults. |
| Privacy disclosure and no hidden telemetry | Partial | `ff/{privacy,telemetry}.py`, `Core/Disclosure.swift`, `docs/what-leaves-your-computer/index.html` → `desktop/src/settings.tsx` distinguishes local demo, cloud planner, PTT/synthesis and Live outbound data; selected-window screenshots remain separately opt-in. No exhaustive per-provider outbound or retention matrix. |

## Brain, protocol, providers, and tools

| Capability | Status | Freefall → openSkydive |
| --- | --- | --- |
| Separate client and brain | Aligned | `ff/server/`, `Client/{BrainProcess,BrainConnection}.swift` → `native/{brain_link,bin/openskydive-brain}.rs`: Tauri starts task-scoped Rust child; reference can reuse a server. |
| Public reusable server / independently addressable remote brain | Partial | `ff/cli.py:cmd_serve`, `Client/BrainConnection.swift`, `clients/core/` → `openskydive-brain --serve` accepts sequential, authenticated loopback sessions without restarting. No LAN binding, multi-client operation, or desktop attach UI. |
| JSON control events and versioning | Partial | `protocol/freefall-protocol.v1.json`, `ff/server/dispatch.py`, `Core/Protocol.swift` → `native/brain_link.rs`: own hello and request/receipt/voice/interruption messages; no wire compatibility, NACK, independent live start/state/activity/transcript, clock or task events. |
| Binary media header | Aligned | `protocol/README.md`, `Core/MediaFrame.swift` → `crates/protocol/src/media.rs`: 13-byte kind/timestamp/sequence header with JPEG and PCM types; no claim of session interoperability. |
| AX query, table grounding and frame metadata | Partial | `ff/elements.py`, `Core/ElementTable.swift`, `protocol/freefall-protocol.v1.json` → `crates/platform/src/windows.rs`, `crates/protocol/src/lib.rs`: scoped UIA snapshot IDs; no separately queryable AX/grounding or frame-to-display metadata events. |
| Stream line-shaped commands and reparse at client | Partial | `ff/brain/loop.py`, `ff/commands.py`, `Core/Commands.swift` → `crates/brain/src/planner.rs`, `crates/protocol/src/command.rs`: first complete streamed JSON action per observation converts to one local wire line; not a cloud command-line stream executing multiple commands. |
| Movement, coordinates, mouse buttons and drag | Partial | `ff/act/{mapping,events}.py`, `Core/EventPlan.swift` → typed element click/double-click/scroll; no raw move, drag, arbitrary button and count, or mouse hold grammar. |
| Keyboard, typing, wait and hold/release grammar | Partial | `ff/commands.py`, `ff/act/keys.py` → `crates/protocol/src/command.rs`, `crates/platform/src/windows.rs`: typed key chord, set value and editor writes; no explicit wait or key holds. |
| Open apps or folders | Partial | `Core/OpenTarget.swift`, `ff/instant.py` → guarded Windows app enum; no arbitrary folder or Background app launching. |
| Instant commands and repeat | Partial | `ff/instant.py`, `Client/ClientSession.swift` → `crates/brain/src/planner.rs`: exact local commands incl. show window/select all and calculator launch, not full pointer click, scrolling, tab/zoom/key, quoted typing/open and time-bound again/a-little-more grammar. |
| Typed for-me/done/risky/stale and offline decisions | Aligned | `ff/decide/local.py`, `ff/decide/base.py` → `crates/brain/src/{lib,planner}.rs`: bounded fields and conservative local heuristic. |
| Provider structured decisions and decider selection | Partial | `ff/decide/structured.py` → `crates/brain/src/planner.rs`: optional structured decision returned with proposal; no independently selectable backend. |
| OpenAI Decisions and Jev/TypeSafe deciders | Partial | `ff/decide/{openai_decisions,jev}.py` → standalone CLI `decide` and `crates/brain/src/decisions.rs` send explicit text evidence and validate four predicate probabilities. No image, score, choice, OpenRouter route, automatic planner integration, or real-provider validation. |
| OpenAI-compatible Chat Completions | Aligned | `ff/providers/openai_compatible.py` → `crates/brain/src/planner.rs`: thin streaming HTTP adapter with custom endpoint. |
| Ollama, LM Studio, vLLM | Partial | `ff/config.py`, `ff/providers/openai_compatible.py` → compatible endpoint route, no dedicated selectors, defaults, diagnostics, or per-server verification. |
| OpenAI Responses API | Aligned | `ff/providers/openai_responses.py` → selectable OpenAI Responses planner in `crates/brain/src/planner.rs`, with streaming text/image input, storage disabled by request, typed output and the same local execution gate. HTTP transport verified against a mock, not a live account. |
| Anthropic Messages and Gemini streaming | Aligned | `ff/providers/{anthropic,gemini}.py` → `crates/brain/src/planner.rs`: mock-tested thin HTTP adapters. |
| OpenRouter | Partial | `ff/providers/openrouter.py` → generic OpenAI-compatible endpoint can be configured, no native adapter settings or verification. |
| Gemini Computer Use | Partial | `ff/providers/gemini_computer_use.py` → `crates/brain/src/planner.rs` sends selected-window screenshots only by opt-in and grounds click, replacement text, scroll, and a custom point-bound key-chord call to uniquely matched accessibility elements. Model safety blocks stop the step; supported actions still require local confirmation. No drag, ungrounded keyboard gestures, or real cloud validation. |
| ChatGPT subscription via restricted Codex CLI | Missing | `ff/providers/chatgpt.py`, `Core/ChatGPTPlan.swift`, `App/ChatGPTPlanOption.swift` → `scripts/codex-readonly-smoke.py` probes an isolated unauthenticated Codex app-server. No planner integration, one-tool model turn, or login integration. |
| Fake/demo provider | Aligned | `ff/providers/fake.py`, `ff/live/fake.py` → local Demo planner and separate loopback Live test mocks. |
| Live OpenAI Realtime and Gemini Live adapters | Partial | `ff/live/{openai,gemini,agent}.py` → `native/{live,brain_link}.rs`: persistent per task, single `propose_action` tool, local gate. A bounded reconnect can replan a written task with existing receipts after a dropped provider socket; spoken turns and provider-owned conversation/audio history are not replayed. |
| Qwen Omni realtime (experimental upstream) | Partial | `ff/live/qwen.py`, `ff/live/resolve.py` → experimental DashScope WebSocket transport in `native/live.rs`: Qwen-specific JPEG event, 16 kHz input, PCM playback, and gated tool calls. Verified with a mock, not a real DashScope account. |
| Live `find`, `check`, `say`, `task` | Partial | `ff/live/agent.py` → `native/live.rs` supplies read-only label lookup and enabled-state checks scoped to the current UIA snapshot. `say` sends a plain-text panel update; `task` reports current planning progress. No visual fallback, semantic decision query, task queue mutation, or regular-planner delegation. |
| MCP stdio/HTTP and observe/run/status/tasks/act/decide/point/stop/set mode tools | Partial | `ff/mcp/`, `README.md` → `openskydive mcp --stdio --window ID` exposes only a read-only fixed-window accessibility observation. No HTTP, outbound MCP client, screenshots, or task and input tools. |
| Dexter pointer lane | Partial | `ff/point/{dexter,gestures,wire}.py`, `ff/cli.py` → `crates/brain/src/pointer.rs` defines pluggable, snapshot-bound element inference. The CLI defaults to local exact accessibility-label matching and prints a Guide highlight. No Dexter transport, visual inference, gesture stream, or input. |

## Screen, voice, and realtime

| Capability | Status | Freefall → openSkydive |
| --- | --- | --- |
| Continuous native capture | Partial | `Client/Capture.swift`, `ff/capture/{capturer,backends}.py`: ScreenCaptureKit/mss → `crates/platform/src/capture.rs`, `native/{main,perception}.rs`: selected-window Windows sampling, local watch independent of provider capture; no native push capture backend. |
| Downscale, timestamp, change gate, latest-only | Partial | `Client/FrameGate.swift`, `ff/capture/{gate,ring}.py` → Windows JPEG downscale and timestamped wire; exact JPEG equality and latest watch value, no visual drift threshold or reference frame ring. |
| Retina / mixed-DPI multi-display capture and pointer display selection | Partial | `Client/Displays.swift`, `Core/CapturePlan.swift`, `ff/capture/displays*.py` → `desktop/src/floating.ts`, `native/main.rs`: monitor-aware docking/overlay placement, no equivalent selectable screen capture or Retina stream validation. |
| Whole-display capture and private single-app masking | Missing | `Client/Capture.swift`, `Core/CapturePlan.swift` → deliberately one selected window, not an entire app's windows over a masked display; no whole-display sharing. |
| Own-window exclusion and configurable excluded apps | Partial | `Client/OwnWindows.swift`, capture `--exclude-app` → `crates/platform/src/windows.rs`: assistant is not a selectable target; no per-app exclusions or display masking. |
| Mic PCM / WAV test injection | Aligned | `Client/Audio.swift`, `ff/audio/sources.py` → `native/voice.rs`: cpal 24 kHz PCM, debug WAV for PTT, both use normal transcription transport. |
| PTT partial captions, STT and endpointing | Aligned | `ff/audio/{stt,vad,voice}.py` → `native/{voice,brain_link}.rs`, `desktop/src/voice.ts`: OpenAI-compatible STT, periodic partial and final transcript, energy endpointing. |
| Act on a complete partial voice request | Partial | `ff/audio/voice.py` batches addressed-to-agent and `intent_complete` → `native/{voice,speech,brain_link}.rs`, `desktop/src/voice.ts`: OpenAI-compatible PTT can submit once per capture when two partials agree and the model marks it addressed and complete. Windows E2E verifies a Notepad write before key release or final transcription using mocked WAV/STT. Live adapters still do not request an early response from partial speech. |
| Spoken replies and interruptible local/remote TTS | Partial | `Client/Speech.swift`, `ff/commands.py` → `native/speech.rs`, `desktop/src/workspace.tsx`: optional Windows SAPI/provider TTS on completion, not streaming narration of every reply. |
| Live duplex PCM and server VAD | Aligned | `ff/live/{openai,gemini}.py`, `Client/Audio.swift` → `native/{live,voice,brain_link}.rs`: opt-in mic, 20 ms PCM, direct playback and provider VAD, verified at mock transport level only. |
| Live transcript and speaking indicators | Partial | `ff/live/agent.py`, `Client/ClientSession.swift` → mic on/mute and local task status; no Live partial input/output transcript or separate speaking/activity state. |
| Barge-in and uninterrupted Live session | Partial | `ff/live/agent.py`, `Client/ClientSession.swift` → `native/{live,brain_link,main}.rs`: stops playback and cancels pending work, but tears down task/session. Doesn't undo sent input. |
| User steering and redirect | Partial | `Client/ClientSession.swift`, `ff/server/session.py` → `desktop/src/workspace.tsx`, `native/main.rs`: new typed instruction revokes old run and observes fresh; not same-session voice redirection. |
| Screen + duplex audio + pre-end-of-speech action concurrently | Partial | `ff/live/agent.py`, `README.md` → binary lanes can run concurrently and completed provider tools immediately enter the gate; no test of all modalities crossing an actual action while capture is still active, and no guaranteed provider response before VAD ends a turn. |

### What actually runs concurrently

1. `native/main.rs:propose` starts a Live child for either provider, subscribes
   to its media events, and starts `start_live_screen` only when screenshot
   sharing is explicitly enabled. Independently, `voice::live_audio` starts
   playback and starts recording only after unmute.
2. `brain_link::drive_live` multiplexes child PCM output, latest-frame
   updates and PCM input while the observation is waiting for a tool.
   `live::dispatch` forwards audio and completed tool arguments independently
   of VAD-end events. Both providers therefore *can* deliver a tool while
   the mic is active from the client's perspective; their default automatic
   response behavior does not prove this will happen before speech ends.
3. Tool arguments pass through the line parser, gate, companion-arrival
   check, expiry, cancellation and window/element revalidation. The mock
   test `live_mocks_receive_changed_frames_and_tools_use_the_drive_gate`
   verifies individual inbound/outbound media and tool/interrupt paths. It
   is not a hardware or real-provider concurrency demonstration.
4. The OpenAI-compatible PTT capture can emit an intent while listening,
   using a typed completeness decision. It starts an ordinary gated task;
   it is not a Live provider turn. Listen-first OpenAI still sends no early
   `response.create`, and listen-first Gemini sets `turnComplete: false`.
   Do not infer real-provider pre-endpoint action from the mock media tests.

## CLI, verification, and distribution

| Capability | Status | Freefall → openSkydive |
| --- | --- | --- |
| `doctor`, versions and provider ping | Partial | `ff/cli.py`: `--version`, `doctor --ping/--ping-spec` and permissions, model/key/local server diagnostics → `crates/cli/src/main.rs`: build/platform output only. |
| Offline demo | Aligned | `freefall-client/OverlayDemo.swift`, `ff/providers/fake.py` → demo fixture CLI and desktop planner. Freefall Python CLI does not declare a top-level `demo` subcommand. |
| `run` and common CLI flags | Partial | `ff/cli.py` → Windows CLI `run --window ID --text TEXT --provider demo --dry-run --quiet` previews a task against fresh accessibility data without input or image sharing. Other providers, desktop execution, capture settings, and voice/Live flags are not implemented here. Do not add approval bypasses. |
| Headless Swift and Rust clients | Partial | `app/Sources/freefall-client/`, `clients/{core,windows,linux}/` → Rust CLI can enumerate actual Windows targets and preview an offline plan without the GUI. No independent brain connection, Linux native client, audio, or gated execution in the CLI. |
| Six-clock JSONL / `replay` | Partial | `ff/{clock,telemetry}.py`, `ff/cli.py`, `Client/ClientSession.swift` → local Latency panel shows PTT speech detection to first native action attempt, action start to next available JPEG, and a shared planning frame to parsed planner result. Live speech/frame correlation and six-clock per-run JSONL or replay are not implemented. |
| `bench capture` and `bench live` | Partial | `ff/bench_live.py`, `ff/cli.py` → `bench capture` reports local selected-window capture p50/p95, change count and encoded bytes; `bench live` runs the Cargo loopback fixture and summarizes mock startup and request-to-gated-proposal-plus-audio timings. No real audio-to-action timing or six-clock trace. |
| Python/Swift/Rust protocol and parser conformance | Partial | `protocol/README.md`, `tests/test_protocol_spec.py`, Swift tests and `clients/core/tests/` → Rust schema + TS generation, protocol round-trip and spawned child mocks; no cross-implementation Freefall wire test (not wire-compatible). |
| Engine, policy, voice, latency and UI fixtures | Partial | `tests/`, `app/Tests/`, `app/Sources/FixtureApp/`, `clients/scripts/fake_brain.py` → Rust tests, HTTP/WS mocks, Calculator/Notepad UIA and SendInput/WAV E2E; real cloud/mobile/macOS voice and sustained multimedia stress not established. |
| Native macOS 14+, Windows and Linux | Partial | `README.md`, `clients/README.md`: macOS flagship, experimental Windows/Linux clients vary by feature → Windows implementation, cross-platform Rust/Tauri structure without equivalent macOS AX/ScreenCaptureKit or Linux AT-SPI execution. |
| Install/build, local stable signing, permissions and CI | Partial | `Makefile`, `scripts/install.sh`, `app/scripts/`, `.github/workflows/` → Windows NSIS, macOS DMG, and Ubuntu DEB build jobs with tag-triggered draft releases. No signing/notarization or equivalent local install script; non-Windows native use is not established. |

## Production priorities

The following gaps remain separate implementation work:

- **Whole-display capture, per-app sharing and curated screenshots:** the
  existing Windows capture backend prints one bound HWND. An opt-in monitor
  source needs a fail-closed compositor that protects excluded windows across
  movement, overlap and physical/logical pixel boundaries. No broadening of
  the current capture scope was shipped. Evidence captures exercise actual
  workflows, not the reference's separate synthetic presentation renderer.
- **Ink:** circles and arrows are scoped to an accessible control selected
  in the inspector. Freehand drawing and provider-driven ink remain open.
- **Decisions and provider adapters:** the standalone Decisions/Jev CLI
  does not replace the bundled planner decision. Gemini Computer Use still lacks
  drag and a provider-side acknowledgement path.
  Codex CLI 0.178.0 was installed from npm and its app-server reported a
  read-only ephemeral thread and zero MCP servers using an isolated
  configuration. A real account, a one-tool model turn and exclusion of tools
  in a deployment with configured servers are still unverified.
- **Live tools, MCP, and pointer lane:** the Live lookups use UIA observations
  only, and the task tool is read-only; planner delegation remains separate.
  MCP stdio inspection does not grant any action capability. The local pointer
  lane produces Guide highlights from accessibility labels. Dexter-style
  visual inference still needs an explicitly scoped, masked frame source and
  an available inference server.

1. Prove concurrency with scripted PCM, changed frames, provider audio,
   and a gated tool before the input stream ends, for both Live adapters.
   Keep this separate from any claim about when a real provider emits tools.
2. Add human takeover without confusing injected input for physical input.
   Treat partial-transcript action as explicit intent evaluation, not keyword
   matching; never relax the native gate.
3. Close the missing adapters, commands, MCP and platform packaging gaps.
   Treat whole-display sharing as explicit consent, not as a parity default.
