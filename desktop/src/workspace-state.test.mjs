import assert from "node:assert/strict";
import test from "node:test";
import { languages, localCommand, resolveLanguage } from "./locale.ts";
import { messageKeys, translate, translateIntent } from "./messages.ts";
import { auditEntry, decodeSettings, defaults, filterModels, finishOnboarding, loadAudit, needsOnboarding, onboardingSteps, providers, saveAudit, saveSettings, selectProvider } from "./workspace-state.ts";
import { usesOfflineSpeech } from "./workspace-state.ts";

test("reads legacy settings and migrates them to version 2 without storing extra fields", () => {
  let raw = JSON.stringify({ ...defaults, provider: "gemini_live", endpoint: "wss://example.invalid", key: "test-only" });
  const settings = decodeSettings(raw);
  assert.equal(settings.provider, "gemini_live");
  assert.equal(settings.endpoint, "wss://example.invalid");
  assert.equal(settings.language, "system");
  assert.equal(Object.hasOwn(settings, "key"), false);
  saveSettings(settings, { getItem: () => raw, setItem: (_key, value) => { raw = value; } });
  assert.deepEqual(JSON.parse(raw), { version: 2, settings });
  assert.deepEqual(decodeSettings(raw), settings);
});

test("existing version-one settings inherit the OS language, and explicit overrides persist", () => {
  const legacy = '{"version":1,"settings":{"provider":"open_ai","model":"fixture"}}';
  assert.equal(decodeSettings(legacy).language, "system");
  const settings = { ...decodeSettings(legacy), language: "ja" };
  let saved;
  saveSettings(settings, { getItem: () => legacy, setItem: (_key, value) => { saved = value; } });
  assert.equal(decodeSettings(saved).language, "ja");
  for (const [system, expected] of [["zh-Hans-CN", "zh-CN"], ["ja-JP", "ja"], ["ko-KR", "ko"], ["de-DE", "en"]]) {
    assert.equal(resolveLanguage("system", system), expected);
  }
  assert.equal(resolveLanguage("en", "zh-CN"), "en");
});

test("all catalog entries are translated and retain their interpolation fields", () => {
  const tokens = value => [...value.matchAll(/\{\w+\}/g)].map(match => match[0]).sort();
  for (const key of messageKeys) {
    for (const language of languages.slice(1)) {
      const translated = translate(language, key);
      assert.notEqual(translated, key, `${language}: ${key}`);
      assert.deepEqual(tokens(translated), tokens(key), `${language}: ${key}`);
    }
  }
  assert.equal(translateIntent("zh-CN", "Replace text in Text Editor."), "替换 Text Editor 中的文本。");
  assert.equal(translateIntent("ja", "Already localized そのまま"), "Already localized そのまま");
});

test("stop and continue are exact commands in all four languages", () => {
  for (const phrase of [" STOP ", "停止", "停止する", "중지"]) assert.equal(localCommand(phrase), "stop");
  for (const phrase of ["continue", "继续", "続ける", "계속"]) assert.equal(localCommand(phrase), "continue");
  assert.equal(localCommand("type stop"), undefined);
});

test("first-run setup is remembered separately from provider preferences", () => {
  const entries = new Map();
  const storage = { getItem: key => entries.get(key) ?? null, setItem: (key, value) => entries.set(key, value) };
  assert.equal(needsOnboarding(storage), true);
  assert.deepEqual(onboardingSteps, ["Permissions", "Provider", "Data disclosure", "Local test"]);
  saveSettings(defaults, storage);
  assert.equal(needsOnboarding(storage), true);
  finishOnboarding(storage);
  assert.equal(needsOnboarding(storage), false);
  assert.deepEqual(decodeSettings(storage.getItem("openSkydive.settings")), defaults);
});

test("invalid values do not opt into media or replace a future version", () => {
  assert.deepEqual(decodeSettings('{'), defaults);
  assert.deepEqual(decodeSettings('{"provider":"unsupported","share_image":"true","spoken_reply":true}'), defaults);
  const future = '{"version":3,"settings":{"share_image":true}}';
  assert.deepEqual(decodeSettings(future), defaults);
  saveSettings(defaults, { getItem: () => future, setItem: () => assert.fail("overwrote future version") });
});

test("presets follow the reference order, select a recommendation, and reset outbound screen consent", () => {
  assert.deepEqual(providers.slice(0, 7).map(([id]) => id), ["open_router", "open_ai", "anthropic", "gemini", "ollama", "codex", "demo"]);
  assert.equal(providers.at(-1)[0], "custom");
  assert.equal(defaults.provider, "open_router");
  const selected = selectProvider({ ...defaults, share_image: true, model: "old", endpoint: "https://example.invalid" }, "ollama");
  assert.equal(selected.model, "qwen2.5vl:7b");
  assert.equal(selected.endpoint, "");
  assert.equal(selected.share_image, false);
  assert.deepEqual(filterModels(["google/gemini", "qwen:7b", "qwen:14b"], " QWEN:7 "), ["qwen:7b"]);
});

test("local model onboarding, progress, and storage recovery are translated", () => {
  for (const phrase of ["Use a free local model (no key)", "Set up real-time voice", "Download model",
    "Cancel download", "Retry download", "Not enough available storage. Free up disk space and retry."]) {
    for (const language of ["zh-CN", "ja", "ko"]) assert.notEqual(translate(language, phrase), phrase);
  }
});

test("voice uses offline recognition for Ollama or a missing speech provider", () => {
  assert.equal(usesOfflineSpeech("ollama", "checking", false), true);
  assert.equal(usesOfflineSpeech("open_router", "ready", false), true);
  assert.equal(usesOfflineSpeech("open_ai", "missing", false), true);
  assert.equal(usesOfflineSpeech("custom", "missing", true), false);
  assert.equal(usesOfflineSpeech("open_ai_realtime", "ready", false), false);
  assert.equal(decodeSettings('{"spoken_reply":"off"}').spoken_reply, "off");
});

test("a legacy compatible endpoint and its model survive as a Custom preset", () => {
  const settings = decodeSettings('{"version":1,"settings":{"provider":"open_ai","baseUrl":"http://127.0.0.1:8080/v1","model":"local"}}');
  assert.equal(settings.provider, "custom");
  assert.equal(settings.endpoint, "http://127.0.0.1:8080/v1");
  assert.equal(settings.model, "local");
  assert.equal(decodeSettings('{"provider":"open_ai","endpoint":"https://api.openai.com/v1/"}').provider, "open_ai");
});

test("audit history persists only bounded receipt metadata and ignores previews", () => {
  const proposal = { id: "one", window: "selected-window", action: { kind: "type_text", element: "editor", text: "private text", intent: "private intent" } };
  assert.equal(auditEntry(proposal, "preview", 10), undefined);
  const entry = auditEntry(proposal, "verified", 10);
  assert.deepEqual(entry, { id: "one", window: "selected-window", time: 10, verb: "type_text", element: "editor", status: "verified" });
  let raw;
  saveAudit(Array.from({length: 110}, (_, index) => ({ ...entry, id: String(index) })), {setItem: (_key, data) => { raw = data; }});
  assert.equal(loadAudit({getItem: () => raw}).length, 100);
  assert.doesNotMatch(raw, /private|snapshot|jpeg/);
  assert.deepEqual(loadAudit({getItem: () => "[null,{}]"}), []);
});
