import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import type { Mode, Proposal, Status, Update } from "./protocol";
import "./style.css";

type TargetWindow = { id: string; title: string };
type Provider = "demo" | "open_ai" | "anthropic" | "gemini";
type Settings = { provider: Provider; endpoint: string; model: string; share_image: boolean };
const defaults: Settings = { provider: "demo", endpoint: "", model: "", share_image: false };
const modes: [Mode, string][] = [["guide", "Guide"], ["dry-run", "Dry-run"], ["drive", "Drive"]];
const providers: [Provider, string][] = [
  ["demo", "Offline demo"], ["open_ai", "OpenAI-compatible"], ["anthropic", "Anthropic"], ["gemini", "Gemini"],
];
const messages: Record<Status, string> = {
  preview: "Preview only. No input was sent.",
  verified: "Verified in a fresh observation of the selected window.",
  applied: "Action sent. The selected window was observed again.",
  unverified: "The write was attempted, but the result could not be verified.",
  denied: "Approval declined. No input was sent.",
  stopped: "Stopped. Any completed write is not undone.",
  done: "Planner reports the task is complete.",
  step_limit: "Step limit reached. Review the result in the selected window.",
};

function loadSettings(): Settings {
  try {
    return { ...defaults, ...JSON.parse(localStorage.getItem("openSkydive.settings") ?? "{}") };
  } catch {
    return defaults;
  }
}

function Overlay() {
  const [intent, setIntent] = useState("");
  useEffect(() => {
    document.documentElement.classList.add("overlay");
    const subscription = listen<string>("highlight", event => setIntent(event.payload));
    return () => { void subscription.then(unlisten => unlisten()); };
  }, []);
  return <div className="outline">{intent && <span>{intent}</span>}</div>;
}

function Panel() {
  const [windows, setWindows] = useState<TargetWindow[]>([]);
  const [target, setTarget] = useState("");
  const [mode, setMode] = useState<Mode>("guide");
  const [request, setRequest] = useState("");
  const [settings, setSettings] = useState(loadSettings);
  const [key, setKey] = useState("");
  const [proposal, setProposal] = useState<Proposal>();
  const [status, setStatus] = useState("Choose a window to begin.");
  const [busy, setBusy] = useState(false);
  const operation = useRef(0);

  async function refresh() {
    try {
      const available = await invoke<TargetWindow[]>("list_windows");
      setWindows(available);
      if (!available.length) setStatus("Open an editor, then refresh the window list.");
      setTarget(value => available.some(window => window.id === value) ? value : "");
    } catch (error) { setStatus(String(error)); }
  }

  useEffect(() => {
    void refresh();
    const subscription = listen("task-stopped", () => {
      operation.current++;
      setBusy(false);
      setProposal(undefined);
      setStatus(messages.stopped);
    });
    return () => { void subscription.then(unlisten => unlisten()); };
  }, []);

  useEffect(() => { localStorage.setItem("openSkydive.settings", JSON.stringify(settings)); }, [settings]);

  async function run(callback: () => Promise<void>) {
    const revision = operation.current;
    setBusy(true);
    try { await callback(); }
    catch (error) { if (revision === operation.current) setStatus(String(error)); }
    finally { if (revision === operation.current) setBusy(false); }
  }

  function start() {
    const revision = ++operation.current;
    setProposal(undefined);
    setStatus("Observing the selected window…");
    void run(async () => {
      const next = await invoke<Update>("propose", { request: { window: target, request, mode }, settings });
      if (revision !== operation.current) return;
      showUpdate(next);
    });
  }

  function approve(id: string) {
    const revision = operation.current;
    void run(async () => {
      const result = await invoke<Update>("approve", { id });
      if (revision !== operation.current) return;
      showUpdate(result);
    });
  }

  function showUpdate(update: Update) {
    setProposal(update.proposal ?? undefined);
    setStatus(update.proposal?.needs_approval
      ? `Step ${update.step + 1}: waiting for your approval.`
      : `${messages[update.status]}${update.note ? ` ${update.note}` : ""}`);
  }

  async function stop() {
    try { await invoke("stop"); }
    catch (error) { setStatus(String(error)); }
  }

  return (
    <main>
      <header>
        <div><p className="eyebrow">DESKTOP GUIDE</p><h1>openSkydive</h1></div>
        <button type="button" className="stop" onClick={() => void stop()}>Stop <kbd>Esc ×2</kbd></button>
      </header>
      <form onSubmit={event => { event.preventDefault(); start(); }}>
        <label htmlFor="target">Selected window</label>
        <div className="row">
          <select id="target" value={target} disabled={busy} onChange={event => { if (proposal) void stop(); setTarget(event.target.value); }}>
            <option value="">Choose a window…</option>
            {windows.map(window => <option key={window.id} value={window.id}>{window.title}</option>)}
          </select>
          <button type="button" disabled={busy} onClick={() => void refresh()}>Refresh</button>
        </div>
        <fieldset disabled={busy}>
          <legend>Mode</legend>
          <div className="modes">{modes.map(([value, label]) =>
            <label key={value}>
              <input type="radio" name="mode" checked={mode === value} onChange={() => { if (proposal) void stop(); setMode(value); }} />
              <span>{label}</span>
            </label>)}</div>
        </fieldset>
        <label htmlFor="request">What should we do?</label>
        <textarea id="request" rows={2} maxLength={2000} value={request} disabled={busy}
          placeholder="Try “show editor” or “type hello”" onChange={event => setRequest(event.target.value)} />
        <div className="row">
          <button className="primary" disabled={!target || !request.trim() || busy}>Find the next step</button>
          <button type="button" disabled={busy || !target} onClick={() => void run(async () => {
            const count = await invoke<number>("reobserve", { target });
            setStatus(`Fresh observation: ${count} visible elements.`);
          })}>Re-observe</button>
        </div>
      </form>
      <section className="result" aria-live="polite">
        <p className="eyebrow">SESSION</p>
        <p>{status}</p>
        {proposal && <div>
          <p><strong>{proposal.action.intent}</strong></p>
          {(proposal.action.kind === "type_text" || proposal.action.kind === "set_value") && <blockquote>{proposal.action.text}</blockquote>}
          {proposal.needs_approval && <div className="row">
            <button disabled={busy} type="button" className="primary" onClick={() => approve(proposal.id)}>Review approval</button>
            <button disabled={busy} type="button" onClick={() => void stop()}>Cancel proposal</button>
          </div>}
        </div>}
      </section>
      <details>
        <summary>Model &amp; privacy</summary>
        <label htmlFor="provider">Provider</label>
        <select id="provider" value={settings.provider} disabled={busy}
          onChange={event => { setKey(""); setSettings({ ...defaults, provider: event.target.value as Provider }); }}>
          {providers.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select>
        {settings.provider !== "demo" && <>
          <p className="muted">Your request and accessibility labels and values for the selected window are sent to this provider.</p>
          <label htmlFor="endpoint">Provider base URL (optional)</label>
          <input id="endpoint" value={settings.endpoint} onChange={event => {
            setKey(""); setSettings({ ...settings, endpoint: event.target.value });
          }} />
          <label htmlFor="model">Model name</label>
          <input id="model" value={settings.model} onChange={event => setSettings({ ...settings, model: event.target.value })} />
          <label htmlFor="key">API key</label>
          <div className="row">
            <input id="key" type="password" autoComplete="off" value={key} onChange={event => setKey(event.target.value)} />
            <button disabled={busy || !key} onClick={() => void run(async () => {
              await invoke("save_key", { settings, key });
              setKey("");
              setStatus("Key saved in the OS keychain.");
            })}>Save key</button>
            <button disabled={busy} onClick={() => void run(async () => {
              await invoke("save_key", { settings, key: "" });
              setKey("");
              setStatus("Key removed from the OS keychain.");
            })}>Remove key</button>
          </div>
          <label className="checkbox"><input type="checkbox" checked={settings.share_image}
            onChange={event => setSettings({ ...settings, share_image: event.target.checked })} />
            Share a screenshot of the selected window with this provider
          </label>
        </>}
      </details>
    </main>
  );
}

createRoot(document.getElementById("root")!).render(new URLSearchParams(location.search).has("overlay") ? <Overlay /> : <Panel />);
