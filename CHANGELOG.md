# Changelog

## 0.1.2

- Added offline voice transcription with multilingual Whisper Base for English, Simplified Chinese, Japanese, and Korean, with partial transcripts during speech.
- Added an Offline voice step to Ollama onboarding. Download the 148 MB model with progress and cancellation; the app verifies its SHA-256 before installing it.
- Added offline system speech replies using Windows SAPI, macOS `say`, or Linux eSpeak NG, with playback interruption when speech is detected during listening.
- Set the macOS installer deployment target to 10.15 for Whisper's native dependencies.

See the [bilingual release notes](docs/RELEASE_NOTES_v0.1.2.md) for installation details and known limitations.

## 0.1.1

- Added guided key-free local model setup. On Windows, install and start Ollama, then download a recommended Qwen vision model with progress, cancellation, and recovery actions.
- Added provider presets with recommended defaults, per-provider OS keychain storage, searchable model discovery, manual entry, and a connection test.
- Put voice controls first in the floating and mini panels, with input levels, supported transcripts, and action feedback. Added cloud, real-time voice, and local setup choices to onboarding.
- Applied the Waypoint desktop companion brand to the app and installers. Updated the bilingual documentation and screenshot gallery.

See the [bilingual release notes](docs/RELEASE_NOTES_v0.1.1.md) for installation details and known limitations.

## 0.1.0

- Floating and mini desktop panels, a first-run setup wizard, and persistent English, Simplified Chinese, Japanese, and Korean preferences.
- Desktop guidance, dry-run previews, approved Background actions, and guarded Drive execution on Windows.
- Companion highlights, local accessibility inspection and annotations, per-app/action policies, approval expiry, and action receipts with visual-only replay.
- Offline planner, HTTP model adapters, experimental Live adapters, push-to-talk, Windows speech, and mock timing benchmarks.
- Bounded planner restart, typed Live replanning after a disconnect, and fresh-observation continuation for supported interrupted non-Live tasks.
- Unsigned installer workflows for Windows, macOS, and Linux. Native desktop automation is Windows-only.

See the [bilingual release notes](docs/RELEASE_NOTES_v0.1.0.md) for installation details and known limitations.
