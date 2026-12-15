# openSkydive

A desktop guide that shows the next step in a window you choose. Guide teaches,
Dry-run previews, and Drive can carry out a narrowly scoped action you approve.
Inspired by Freefall; this is an independent implementation.

See [the design](docs/DESIGN.md) for the product and trust boundaries.

## Run from source

Install stable Rust and Node.js 22 or later. On Windows, install the Visual
Studio C++ Build Tools, Windows SDK, and WebView2. On macOS and Linux, see the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Native window
observation and writes currently work only on Windows; Drive is limited to
Notepad editors that expose a writable accessibility value.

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
disposable Notepad document, exercise all three modes with the offline planner,
and launch the built app for visual review. No provider credentials are needed.
