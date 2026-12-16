# Privacy

openSkydive runs a desktop client and a local brain process. The offline demo
does not send task data to a provider. Cloud features are optional; the
provider or custom endpoint you configure receives the data below and has
its own privacy and retention terms.

| Feature | Data sent to the configured service |
| --- | --- |
| HTTP planning | Instruction, selected-window context used for grounding, and prior step summaries. Depending on the adapter, context includes element labels, geometry, and some control values. |
| Screenshot sharing | Selected-window JPEGs when enabled. Live sends changed images during the task; Gemini Computer Use requires an image. Screenshots are not redacted. |
| Hold-to-talk | Audio for transcription; transcript text may then go to the planner. Partial transcription can send audio before release. |
| Live | The instruction and selected-window accessibility context; microphone audio only when enabled, and selected-window JPEGs only when screenshot sharing is enabled. |
| Provider speech | Reply text to synthesize. The Windows local speech option does not send it to a provider. |
| CLI decision query | Text supplied explicitly to the command. |

Local preview and the in-panel inspector do not send their own results to a
provider. The read-only MCP observation, when you start it, shares labels and
geometry with the connected MCP client; that client can process or forward
its results independently. API keys saved from Settings are stored via the
OS keychain. Desktop preferences are stored in the WebView's local storage.
The same local storage holds up to 100 action receipts: time, action verb,
status, and opaque window and control identifiers. It does not hold the
request, typed text, or a screenshot for replay; replay uses a new local
observation and does not execute the action. You can clear this history in
the app. Safety rules are stored locally by executable path and action verb.
Development scripts can generate local logs and screenshots in their evidence
directory. The app does not send product analytics by default.

To limit sharing, use the offline demo, turn off screenshot sharing, mute Live,
and avoid selecting windows that contain sensitive material. Removing a key or
stopping a task prevents later use but cannot recall data already transmitted.
