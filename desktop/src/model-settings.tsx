import { invoke } from "@tauri-apps/api/core";
import { LockKeyhole } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "./i18n";
import { LocalModel } from "./local-model";
import { resolveLanguage } from "./locale";
import { filterModels, isLive, preset, providers, selectProvider, type Provider, type Settings } from "./workspace-state";

const reasons: Record<string, string> = {
  invalid_url: "Enter a valid HTTPS provider URL or a local loopback address.",
  missing_key: "Save an API key before testing this provider.",
  bad_key: "The provider rejected this API key or its permissions.",
  keychain: "Cannot read the OS keychain",
  network: "Could not reach the provider. Check the address, service, and network.",
  unavailable: "This endpoint does not offer model discovery. Enter the model name manually.",
  invalid_catalog: "The provider returned an unreadable model list.",
  model_missing: "The selected model is not in the provider’s model list.",
};

export function ModelSettings({ settings, setSettings, visible }: {
  settings: Settings; setSettings: (settings: Settings) => void; visible: boolean;
}) {
  const t = useTranslation();
  const { provider, endpoint, model } = settings;
  const current = useRef(settings);
  current.current = settings;
  const scope = `${provider}: ${endpoint}`;
  const currentScope = useRef(scope);
  currentScope.current = scope;
  const initialScope = useRef(scope);
  const serial = useRef(0);
  const [secret, setSecret] = useState("");
  const [saved, setSaved] = useState(false);
  const [replacing, setReplacing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(false);
  const [models, setModels] = useState<string[]>([]);
  const [search, setSearch] = useState("");
  const [notice, setNotice] = useState("");
  const [keyNotice, setKeyNotice] = useState("");
  const [brain, setBrain] = useState<"Connecting" | "Connected" | "Not reachable">("Connecting");
  const [retry, setRetry] = useState(0);
  const keyPage = preset(provider)[3];
  const needsKey = provider !== "demo" && provider !== "codex" && provider !== "ollama";
  const showCatalog = provider !== "demo" && provider !== "codex";
  const filtered = filterModels(models, search);

  function native() {
    const settings = current.current;
    return { ...settings, language: resolveLanguage(settings.language) };
  }

  async function fetchModels(test: boolean, quiet = false) {
    const operation = ++serial.current;
    const startedScope = currentScope.current;
    setLoading(true);
    setNotice("");
    try {
      const found = await invoke<string[]>("provider_models", { settings: native(), test });
      if (operation !== serial.current || startedScope !== currentScope.current) return;
      setModels(found);
      const selected = current.current;
      if (!test && provider === "ollama" && selected.model === preset(provider)[2] && !found.includes(selected.model) && found.length) {
        setSettings({ ...selected, model: found[0] });
      }
      setNotice(test ? "Connection successful. The model is listed by the provider." : found.length ? "" : "No models returned. Enter a model name manually.");
    } catch (error) {
      if (operation === serial.current && startedScope === currentScope.current && (!quiet || error !== "missing_key")) {
        setNotice(typeof error === "string" && Object.hasOwn(reasons, error) ? reasons[error] : reasons.network);
      }
    } finally {
      if (operation === serial.current && startedScope === currentScope.current) setLoading(false);
    }
  }

  useEffect(() => {
    serial.current++;
    setLoading(false);
    setModels([]);
    setSearch("");
    setSecret("");
    setSaved(false);
    setReplacing(false);
    setNotice("");
    setKeyNotice("");
    if (!visible || !showCatalog) return;
    let disposed = false;
    if (provider === "ollama" && (!endpoint || scope === initialScope.current)) void fetchModels(false, true);
    if (needsKey && (provider !== "custom" || endpoint.trim())) {
      void invoke<boolean>("provider_has_key", { settings: native() }).then(hasKey => {
        if (disposed || currentScope.current !== scope) return;
        setSaved(hasKey);
        if (hasKey && (!endpoint || scope === initialScope.current)) void fetchModels(false, true);
      }, () => {
        if (!disposed) setKeyNotice("Cannot read the OS keychain");
      });
    }
    return () => { disposed = true; serial.current++; };
  }, [scope, visible]);

  useEffect(() => {
    if (!visible) return;
    let disposed = false;
    setBrain("Connecting");
    const timer = window.setTimeout(() => {
      void invoke("check_brain", { settings: native() }).then(
        () => { if (!disposed) setBrain("Connected"); },
        () => { if (!disposed) setBrain("Not reachable"); },
      );
    }, 300);
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [scope, model, visible, retry]);

  async function saveKey(key: string) {
    setSaving(true);
    setKeyNotice("");
    try {
      await invoke("save_key", { settings: native(), key });
      setSecret("");
      setSaved(!!key);
      setReplacing(false);
      setKeyNotice(key ? "Key saved in the OS keychain." : "Key removed from the OS keychain.");
      setRetry(value => value + 1);
      if (key) void fetchModels(false);
      else { serial.current++; setLoading(false); setModels([]); setNotice(""); }
    } catch { setKeyNotice("Cannot update the OS keychain"); }
    finally { setSaving(false); }
  }

  const urlField = <><label htmlFor="endpoint">{t(isLive(provider) ? "WebSocket URL" : "Base URL")} {provider !== "custom" && <span className="muted">{t("(optional)")}</span>}</label>
    <input className="field" id="endpoint" value={endpoint} placeholder={provider === "ollama" ? "http://127.0.0.1:11434" : t("Use provider default")}
      onChange={event => setSettings({ ...settings, endpoint: event.target.value })} /></>;

  return <fieldset disabled={saving} className="grid gap-3">
    <div className="provider-actions"><strong>{t("Local brain")}</strong>
      <span className="brain-state" role="status" data-state={brain}>{t(brain)}</span>
      {brain === "Not reachable" && <button type="button" className="button secondary" onClick={() => setRetry(value => value + 1)}>{t("Retry")}</button>}
    </div>
    <label htmlFor="provider">{t("Provider")}</label>
    <select className="field" id="provider" value={provider} onChange={event => setSettings(selectProvider(settings, event.target.value as Provider))}>
      {providers.map(([id, label]) => <option key={id} value={id}>{t(label)}</option>)}
    </select>
    {provider === "demo" && <p>{t("The offline demo runs locally and doesn’t need an API key.")}</p>}
    {provider === "codex" && <p>{t("ChatGPT plan does not use an API key. Codex CLI planning is not available in this build.")}</p>}
    {provider === "ollama" && <p>{t("Run Ollama on this computer. No API key is needed.")}</p>}
    {visible && provider === "ollama" && <LocalModel endpoint={endpoint} model={model} onSelect={model => setSettings({ ...current.current, model })} />}
    {provider === "open_router" && <p>{t("One key for many models.")}</p>}
    {provider === "custom" && urlField}
    {provider !== "custom" && (provider === "ollama" || endpoint || isLive(provider) || provider === "open_ai_responses" || provider === "gemini_computer_use") &&
      <details className="provider-advanced" key={provider} open={endpoint ? true : undefined}>
        <summary>{t("Advanced connection settings")}</summary>{urlField}
      </details>}
    {needsKey && <>
      <div className="provider-actions">
        <label htmlFor={saved && !replacing ? undefined : "key"}><LockKeyhole size={13} />{t("API key")}</label>
        {keyPage && <button type="button" className="provider-link" onClick={() => {
          void invoke("open_provider_key_page", { provider }).catch(() => setKeyNotice("Could not open the provider’s key page."));
        }}>{t("Get API key")} · {new URL(keyPage).hostname}</button>}
      </div>
      <div className="key-row">
        {saved && !replacing ? <>
          <span>{t("Saved in the OS keychain")}</span>
          <button type="button" className="button secondary" onClick={() => setReplacing(true)}>{t("Replace")}</button>
          <button type="button" className="button ghost" onClick={() => void saveKey("")}>{t("Remove key")}</button>
        </> : <>
          <input className="field" id="key" type="password" autoComplete="off" placeholder={t("Stored in the OS keychain")} value={secret} onChange={event => setSecret(event.target.value)} />
          <button type="button" className="button secondary" disabled={!secret.trim() || (provider === "custom" && !endpoint.trim())}
            onClick={() => void saveKey(secret.trim())}>{t("Save key")}</button>
          {replacing && <button type="button" className="button ghost" onClick={() => { setReplacing(false); setSecret(""); }}>{t("Cancel")}</button>}
        </>}
      </div>
      {keyNotice && <p role="status">{t(keyNotice)}</p>}
    </>}
    {showCatalog && <>
      <label htmlFor="model">{t("Model name")}</label>
      <input className="field" id="model" value={model} onChange={event => setSettings({ ...settings, model: event.target.value })} />
      {models.length > 0 && <>
        <label htmlFor="search-models">{t("Search available models")}</label>
        <input className="field" id="search-models" type="search" value={search} onChange={event => setSearch(event.target.value)} />
        <select className="field" aria-label={t("Available models")} value={filtered.includes(model) ? model : ""}
          onChange={event => setSettings({ ...settings, model: event.target.value })}>
          <option value="" disabled>{t(filtered.length ? "Choose a model" : "No matching models")}</option>
          {filtered.map(id => <option key={id} value={id}>{id}</option>)}
        </select>
      </>}
      <div className="provider-actions">
        <button type="button" className="button secondary" disabled={loading} onClick={() => void fetchModels(false)}>{t("Refresh models")}</button>
        <button type="button" className="button secondary" disabled={loading || !model.trim()} onClick={() => void fetchModels(true)}>{t("Test connection")}</button>
      </div>
      {loading && <p role="status">{t("Reading available models…")}</p>}
      {notice && <p role="status">{t(notice)}</p>}
    </>}
  </fieldset>;
}
