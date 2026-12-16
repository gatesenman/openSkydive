import assert from "node:assert/strict";
import test from "node:test";
import { decodeSettings, defaults, saveSettings } from "./workspace-state.ts";

test("reads legacy settings and migrates them to version 1 without storing extra fields", () => {
  let raw = JSON.stringify({ ...defaults, provider: "gemini_live", endpoint: "wss://example.invalid", key: "test-only" });
  const settings = decodeSettings(raw);
  assert.equal(settings.provider, "gemini_live");
  assert.equal(settings.endpoint, "wss://example.invalid");
  assert.equal(Object.hasOwn(settings, "key"), false);
  saveSettings(settings, { getItem: () => raw, setItem: (_key, value) => { raw = value; } });
  assert.deepEqual(JSON.parse(raw), { version: 1, settings });
  assert.deepEqual(decodeSettings(raw), settings);
});

test("invalid values do not opt into media or replace a future version", () => {
  assert.deepEqual(decodeSettings('{'), defaults);
  assert.deepEqual(decodeSettings('{"provider":"unsupported","share_image":"true","spoken_reply":true}'), defaults);
  const future = '{"version":2,"settings":{"share_image":true}}';
  assert.deepEqual(decodeSettings(future), defaults);
  saveSettings(defaults, { getItem: () => future, setItem: () => assert.fail("overwrote future version") });
});
