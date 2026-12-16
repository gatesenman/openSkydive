# openSkydive design

## Product

Choose one window, type a request, and see the next step and its target. After an
action, inspect the same window again so “command sent” is not presented as
“task verified.” The desktop panel explains when the target cannot be reached
or verified. The first reference workflow is inserting text into a test editor.

| Mode | Behavior |
| --- | --- |
| Guide | Explain and highlight; the person performs the step. Re-observe on request. |
| Dry-run | Preview the proposed operation; send no input. |
| Drive | Execute low-risk actions automatically; pause for inline approval before risky actions. Revalidate the window and target and verify from a new observation. |
| Background | Also requires approval, but only uses target-local accessibility patterns. No fallback to global pointer, keyboard, focus, or launch. |

## Architecture

Tauri 2 hosts a React/TypeScript panel and a click-through overlay. The Rust
host owns native window identity, capture, accessibility, local consent,
cancellation and input, and communicates with the panel through Tauri IPC.
For each task, the host starts a Rust `openskydive-brain` companion and connects
to its ephemeral IPv4 loopback WebSocket at `/v1/session`. The versioned
hello is bound to that child by one-time nonces shared over inherited pipes;
the child loads provider credentials directly from the OS keychain. The
connection carries JSON observations, action receipts, candidate actions and
errors. An opted-in planning screenshot travels as a separate binary message
referenced by the observation's `screen_sequence`. The header is a one-byte
kind tag, float64 elapsed seconds and uint32 sequence (both big endian), then
the payload. Kind 1 is JPEG; kinds 2 and 3 carry 24 kHz mono PCM16
little-endian input and output. Identical screenshots reuse the latest sequence;
an observation with no reference cannot reuse an earlier picture. Model actions
are parsed in the child and emitted one command per step as a newline-terminated
`VERB {arguments}` line inside a JSON control message, for example
`CLICK {"element":"button-id","intent":"Activate OK."}`. The desktop re-parses
the line to a typed action and validates it again. The host owns the task state
machine and gate; it is the only process that can post input. The control
messages are independent of
Freefall. Push-to-talk sends 24 kHz mono PCM16 in short binary frames to the
child. The child uses OpenAI-compatible WAV transcription requests, including
periodic snapshots for partial text; it is not a native streaming STT API.
Release or sustained silence after speech commits the transcript. Microphone
capture and optional spoken replies are separate from screenshot permission.
Windows can speak completion summaries via local SAPI, or play opt-in
provider PCM returned in binary frames.

For local integration, start `openskydive-brain --serve` and feed it one JSON
bootstrap line on stdin: `settings` (the desktop provider settings),
`client_nonce` and `brain_nonce` (two separately generated random v4 UUIDs),
and `listen_first` (boolean). Keep the nonces private. Read the listener port
from stdout. Connect to `ws://127.0.0.1:<port>/v1/session` and exchange
`{"type":"hello","version":1,"nonce":"…"}`: send the client nonce and verify
the returned brain nonce before sending observations. The server does not
accept browser origins, binds only to loopback, and processes one client at a
time. Each connection gets fresh media and provider-session state. Stop the
server through its supervising process; unlike the spawned mode, closing
stdin does not stop it.

The OpenAI Realtime and Gemini Live provider choices keep an upstream
WebSocket open for the duration of a task. With screenshot sharing enabled,
the desktop captures the selected window every second, suppresses identical
images, and keeps only the latest unsent frame. The child forwards frames
even while a Live tool result is pending. Tool arguments become the same
local line commands as other planners; the desktop gate controls execution
and returns a receipt plus fresh observation. Live multiplexes planning,
microphone input, playback and frames rather than locking the session while
waiting for a tool call. Microphone capture is opt-in and defaults to muted.
`cpal` converts the device input to 20 ms mono PCM16 chunks; OpenAI receives
`input_audio_buffer.append`, Gemini receives `realtimeInput.audio`.
The provider's server-side VAD handles endpointing. OpenAI audio deltas and
Gemini inline PCM are relayed on the binary output stream; the desktop plays
them through `cpal` with a bounded, resampled output queue.

On a provider speech interruption or Gemini tool cancellation, the desktop
marks the task stopped before delivering the interruption notification. The
same stop flag is checked by the native executor; playback is silenced and
unsent actions are revoked. An action already delivered to the OS is not
reversible. Interruption takes priority over queued provider PCM. The
interrupted task and its connection end; an explicit new request starts a
fresh task and provider session. This does not force the Live providers to
act before their server-side VAD ends the speech turn.

Push-to-talk remains a separate OpenAI-compatible STT path. Two matching
partial transcripts can be checked by the configured model for an addressed,
complete request. An affirmative decision can submit the request while the
microphone is still listening, through the same native gate. The final
transcript is not submitted again; if it differs, it is left in the composer
for review.

On Windows, physical keyboard presses or pointer input outside the assistant
panel stop the active Drive or Dry-run task. Windows-marked injected events
are ignored; Background and Guide are unaffected. Restarting the task
requires a new request.

The platform trait isolates window listing, observation, revalidation and the
small input surface. Windows UI Automation is the first real accessibility
adapter. macOS AX and Linux AT-SPI report unavailable capabilities until those
adapters can be verified. A cross-platform build does not imply parity of OS
permissions, global hotkeys, or accessible input.

## Contract

`crates/protocol` defines v1 types in Rust. Serde validates the shape of model
actions; policy validates bounds and safety. Schemars and ts-rs export
`protocol/types.schema.json` and `desktop/src/protocol.ts` from the same types.
A task has a mode, request and selected window. Observation returns a fresh ID,
dimensions, optional window image and semantic elements. Rectangles are in
window-relative physical pixels; the native host converts them for the overlay.
Observations contain a bounded, pruned UIA tree with parent IDs. If opted in,
the selected-window screenshot is downscaled to at most 1024 pixels per side.
References to elements are bound to the current observation. A coordinate
fallback can guide the user, but does not authorize blind writes.

Stages: start → observe → plan → policy/preview → approval when required → apply →
re-observe → verify → replan or finish. Drive stops on cancellation, an
unverified text write, or after eight executed actions. Model providers stream a narrow JSONL action
with optional typed `for_me`, `done`, `risky` and `stale` decisions. A
provider can decline or raise risk; it cannot grant permission or downgrade
the local policy. Exact local commands such as `show window`, `select all`,
and `launch calculator` use no provider and go through the same gate.
The brain parses complete bounded records and rejects unknown keys,
actions and malformed targets. Cancellation takes precedence over an
in-flight proposal or stale approval. Preview is not execution.

## Safety and privacy

- Share only the explicitly selected window; do not capture unrelated windows.
  Treat all observed pixels and accessibility strings as untrusted data.
- Guide and Dry-run have no input code path. Background uses only UIA patterns
  and fails if the control does not expose the required pattern. A target app
  may still respond to an accessibility action by changing its own state.
  Drive prefers UIA patterns for
  activation, text replacement, selection, expansion and scrolling. Mouse and
  keyboard fallbacks check the foreground window and element. Launch is limited
  to Calculator and Notepad; there is no arbitrary command or executable.
- Show the exact replacement text and destination in chat. A local allowlist
  identifies low-risk Drive actions; unknown activations, send, purchase,
  delete, closing shortcuts, and launches require inline confirmation bound
  to the proposal. Actual password controls remain excluded from observation
  and execution. The native side checks separately; a provider message is
  not permission. Revalidate
  target identity and bounds, and check focus before injecting input. Refuse
  ambiguity or missing capability.
- Escape twice initiates a native stop independently of model responsiveness.
  The UI also has a Stop button. A completed write cannot be undone by Stop.
- Store provider keys in the OS keychain. Do not put them in prompts, telemetry
  or command history. Make remote-provider media sharing explicit. The offline
  demo uses no provider key and no cloud service.

## Milestones

1. Design, schema, generated declarations and project boundaries.
2. Brain, replayable demo, provider adapters, policy and protocol tests.
3. Native desktop shell, overlay/approval, Windows platform implementation.
4. Scripted Windows E2E against a disposable editor, screenshot evidence;
   build and capability checks on macOS and Linux remain separate.
5. Push-to-talk, more platform adapters and opt-in integrations after the
   selected-window loop is reliable.
