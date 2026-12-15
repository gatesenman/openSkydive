# openSkydive

A desktop guide that shows the next step in a window you choose. Guide teaches,
Dry-run previews, and Drive can carry out a narrowly scoped action you approve.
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
cd desktop
npm ci
npm run tauri dev
```

To test or build without the dev server, first run `npm run build` in
`desktop` for the WebView assets. From the workspace root, run
`cargo test --workspace` and
`cargo run -p skydive-protocol --bin export -- --check` for generated bindings.

On Windows, `npm run tauri build` from `desktop` builds the local executable.
Run `scripts/windows-e2e.ps1` in an interactive PowerShell session to open a
disposable Notepad document, launch Calculator, exercise all three modes and
both multi-step workflows with the offline planner, and launch the built app
for visual review. Close any existing Calculator windows first. No provider
credentials are needed. Windows may refuse to foreground a target for mouse
or keyboard fallback. In that case Drive stops rather than sending input to
another window; the Notepad shortcut check requires the editor to have focus.

Try `compute 12+30` in a fresh Calculator window or `type and select hello`
in a disposable Notepad document. Drive asks you to approve every action,
including each step of a multi-step request. It stops after at most eight
actions. The planner's completion message does not prove that an arbitrary
action had its intended effect.
