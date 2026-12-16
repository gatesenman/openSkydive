import assert from "node:assert/strict";
import test from "node:test";
import { languages, localCommand, resolveLanguage } from "./locale.ts";
import { messageKeys, translate, translateIntent } from "./messages.ts";
import { auditEntry, decodeSettings, defaults, finishOnboarding, loadAudit, needsOnboarding, onboardingSteps, saveAudit, saveSettings } from "./workspace-state.ts";

test("reads legacy settings and migrates them to version 1 without storing extra fields", () => {
  let raw = JSON.stringify({ ...defaults, provider: "gemini_live", endpoint: "wss://example.invalid", key: "test-only" });
  const settings = decodeSettings(raw);
  assert.equal(settings.provider, "gemini_live");
  assert.equal(settings.endpoint, "wss://example.invalid");
  assert.equal(settings.language, "system");
  assert.equal(Object.hasOwn(settings, "key"), false);
  saveSettings(settings, { getItem: () => raw, setItem: (_key, value) => { raw = value; } });
  assert.deepEqual(JSON.parse(raw), { version: 1, settings });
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
  const future = '{"version":2,"settings":{"share_image":true}}';
  assert.deepEqual(decodeSettings(future), defaults);
  saveSettings(defaults, { getItem: () => future, setItem: () => assert.fail("overwrote future version") });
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
