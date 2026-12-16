import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, ChevronDown, CircleAlert, Eye, GripHorizontal, Maximize2, Mic, MicOff, Minus, Monitor, RefreshCw, ScanLine, Settings2, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Conversation, Welcome } from "./conversation";
import { useFloatingWindow } from "./floating";
import { InspectionDialog } from "./inspection";
import { usePerception } from "./perception";
import type { Mode } from "./protocol";
import { SettingsDialog } from "./settings";
import { useVoice } from "./voice";
import { defaults, finishOnboarding, finishTurn, isLive, loadSettings, modelLabel, modes, needsOnboarding, providers, receiveUpdate, runsAutomatically, saveSettings, statusMessage } from "./workspace-state";
import type { PanelUpdate, Provider, TargetWindow, Theme, Turn } from "./workspace-state";

const avatar = new URL("../icon.svg", import.meta.url).href;

export function Workspace() {
  const [windows, setWindows] = useState<TargetWindow[]>([]);
  const [target, setTarget] = useState("");
  const [mode, setMode] = useState<Mode>("guide");
  const [draft, setDraft] = useState("");
  const [theme, setTheme] = useState<Theme>(() => localStorage.getItem("openSkydive.theme") === "light" ? "light" : "dark");
  const [settings, setSettings] = useState(loadSettings);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [setupOpen, setSetupOpen] = useState(needsOnboarding);
  const [inspectionOpen, setInspectionOpen] = useState(false);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [active, setActive] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [liveMic, setLiveMic] = useState(false);
  const [notice, setNotice] = useState("");
  const [liveNotice, setLiveNotice] = useState("");
  const textarea = useRef<HTMLTextAreaElement>(null);
  const chat = useRef<HTMLDivElement>(null);
  const current = useRef<{ id: string; revision: number } | undefined>(undefined);
  const revision = useRef(0);
  const floating = useFloatingWindow();
  const perception = usePerception(target, setNotice);
  const selected = windows.find(window => window.id === target);
  const locked = !!active;
  const voice = useVoice(settings, !!selected && !settingsOpen && !setupOpen && !inspectionOpen, setDraft, start, setNotice);
  const status = voice.state === "starting" ? "Starting mic" : voice.state === "transcribing" ? "Transcribing" : voice.state ? "Listening" : locked && liveMic && isLive(settings.provider) ? "Live mic on" : busy ? "Working" : locked ? "Review step" : perception.frame ? "Watching" : perception.enabled ? "Starting preview" : "Ready";

  async function refresh() {
    try {
      const available = await invoke<TargetWindow[]>("list_windows");
      setWindows(available);
      setTarget(previous => available.some(window => window.id === previous) ? previous : "");
      setNotice(available.length ? "" : "Open an app, then refresh the window list.");
    } catch (error) { setNotice(String(error)); }
  }

  useEffect(() => {
    void refresh();
    const subscription = listen("task-stopped", () => {
      const run = current.current;
      current.current = undefined;
      revision.current++;
      setActive(undefined);
      setBusy(false);
      setLiveNotice("");
      perception.stop();
      if (run) edit(run.id, turn => finishTurn(turn, "stopped", statusMessage.stopped));
    });
    const liveErrors = listen<string>("live-audio-error", event => setNotice(event.payload));
    const liveNotices = listen<string>("live-notice", event => setLiveNotice(event.payload));
    return () => { void subscription.then(unlisten => unlisten()); void liveErrors.then(unlisten => unlisten()); void liveNotices.then(unlisten => unlisten()); };
  }, []);
  useEffect(() => { saveSettings(settings); }, [settings]);
  useEffect(() => { localStorage.setItem("openSkydive.theme", theme); }, [theme]);
  useEffect(() => { if (chat.current) chat.current.scrollTop = chat.current.scrollHeight; }, [turns, busy, floating.collapsed]);

  function edit(id: string, update: (turn: Turn) => Turn) {
    setTurns(existing => existing.map(turn => turn.id === id ? update(turn) : turn));
  }
  async function apply(run: { id: string; revision: number }, update: PanelUpdate) {
    while (revision.current === run.revision) {
      const next = update;
      edit(run.id, turn => receiveUpdate(turn, next));
      if (next.proposal && runsAutomatically(next.proposal)) {
        update = await invoke<PanelUpdate>("execute_automatic", { id: next.proposal.id });
      } else {
        if (!next.proposal?.needs_approval) {
          setActive(undefined);
          if (next.proposal?.mode === "drive" || next.proposal?.mode === "background" || !next.proposal) current.current = undefined;
        }
        if (next.status === "done" && next.note && settings.spoken_reply !== "off" && !voice.state) {
          void invoke("speak_reply", { settings, text: next.note, provider: settings.spoken_reply === "provider" })
            .catch(error => setNotice(String(error)));
        }
        return;
      }
    }
  }

  async function perform(run: { id: string; revision: number }, job: () => Promise<void>) {
    setBusy(true);
    try { await job(); }
    catch (error) {
      if (revision.current === run.revision) {
        edit(run.id, turn => finishTurn(turn, "error", String(error)));
        current.current = undefined;
        try { await invoke("stop"); } catch { /* the task may already be gone */ }
        if (revision.current === run.revision) setActive(undefined);
      }
    } finally { if (revision.current === run.revision) setBusy(false); }
  }

  function start(request: string, listenFirst = false) {
    if (!selected || !request.trim()) return;
    const previous = active;
    const id = String(++revision.current);
    const run = { id, revision: revision.current };
    current.current = run;
    setDraft("");
    setNotice("");
    setLiveNotice("");
    setTurns(turns => [
      ...turns.map(turn => turn.id === previous
        ? finishTurn(turn, "stopped", "Redirected. Completed actions were not undone.")
        : turn),
      { id, request, target: selected.title, mode, steps: [] },
    ]);
    setActive(id);
    void perform(run, async () => {
      const update = await invoke<PanelUpdate>("propose", { request: { window: target, request, mode }, settings, liveMic, listenFirst });
      await apply(run, update);
    });
  }

  function send() {
    if (!selected) return;
    if (draft.trim()) start(draft.trim());
    else if (isLive(settings.provider) && liveMic && !locked) start("Listen for my spoken instruction.", true);
  }

  function decide(id: string, accept: boolean) {
    const run = current.current;
    if (!run || busy) return;
    void perform(run, async () => {
      if (!accept) {
        await invoke("reject", { id });
        if (revision.current !== run.revision) return;
        edit(run.id, turn => finishTurn(turn, "denied", statusMessage.denied));
        current.current = undefined;
        setActive(undefined);
      } else {
        const update = await invoke<PanelUpdate>("approve", { id });
        await apply(run, update);
      }
    });
  }
  async function stop() {
    try { await invoke("stop"); }
    catch (error) { setNotice(String(error)); }
  }

  const mic = settings.provider === "open_ai" ? <button type="button" className="icon-button tool-button"
    aria-label="Hold to talk" aria-pressed={!!voice.state} title="Hold to talk · Ctrl+Space on Windows" disabled={!selected}
    onPointerDown={event => { if (event.button === 0) { event.currentTarget.setPointerCapture(event.pointerId); voice.start(); } }}
    onPointerUp={voice.finish} onPointerCancel={voice.finish} onLostPointerCapture={voice.finish}
    onKeyDown={event => { if (event.key === " " && !event.repeat) { event.preventDefault(); voice.start(); } }}
    onKeyUp={event => { if (event.key === " ") { event.preventDefault(); voice.finish(); } }}
  ><Mic size={16} /></button> : isLive(settings.provider) ? <button type="button" className="icon-button tool-button"
    aria-label="Live microphone" aria-pressed={liveMic} title={liveMic ? "Mute Live mic" : "Enable mic during Live tasks"}
    onClick={() => {
      setLiveMic(!liveMic);
      void invoke("live_mute", { muted: liveMic }).catch(error => setNotice(String(error)));
    }}
  >{liveMic ? <Mic size={16} /> : <MicOff size={16} />}</button> : null;

  return (
    <div className={floating.collapsed ? "mini-wrap" : "shell"} data-theme={theme}>
      {floating.collapsed ? <section className="mini-pill" aria-label="openSkydive mini mode" onPointerDown={event => {
        if (event.button === 0 && !(event.target as HTMLElement).closest("button")) floating.drag();
      }}>
        <img src={avatar} alt="" />
        <div className="mini-caption" role="status">
          <strong>{status}</strong>
          <span>{selected?.title ?? "openSkydive"}</span>
        </div>
        {mic}
        <button type="button" className="icon-button" title="Stop or clear the highlight" aria-label="Stop task" onClick={() => void stop()}><Square size={13} fill="currentColor" /></button>
        <button type="button" className="icon-button" title="Open full chat" aria-label="Expand from mini mode" disabled={floating.moving} onClick={() => void floating.toggle()}><Maximize2 size={14} /></button>
      </section> : <>
        <header className="drag-strip" onPointerDown={event => {
          if (event.button === 0 && !(event.target as HTMLElement).closest("button")) floating.drag();
        }}>
          <img src={avatar} alt="" /><strong>openSkydive</strong>
          <span className="drag-handle"><GripHorizontal size={18} /></span>
          <span className="session-status" title={status}><span className="live-dot" data-busy={busy} />{status}</span>
          <button type="button" className="icon-button" aria-label="Settings" disabled={locked} onClick={() => setSettingsOpen(true)}><Settings2 size={17} /></button>
          <button type="button" className="icon-button" aria-label="Switch to mini mode" title="Mini mode" disabled={floating.moving} onClick={() => void floating.toggle()}><Minus size={17} /></button>
        </header>
        <main className="chat" ref={chat}>
          {!turns.length ? <Welcome target={selected?.title} demo={settings.provider === "demo"} suggest={request => { setDraft(request); textarea.current?.focus(); }} /> :
            turns.map(turn => <Conversation key={turn.id} turn={turn} busy={busy && active === turn.id} active={active === turn.id} decide={decide} />)}
        </main>
        <footer className="composer-wrap">
          {notice && <p className="notice" role="status"><CircleAlert size={13} /> {notice}</p>}
          {liveNotice && <p className="notice" role="status">Live assistant: {liveNotice}</p>}
          <form className="composer" onSubmit={event => { event.preventDefault(); send(); }}>
            <textarea ref={textarea} aria-label="Message" rows={2} placeholder={locked ? "Change direction…" : "Ask me to do something…"} maxLength={2000} value={draft}
              onChange={event => setDraft(event.target.value)} onKeyDown={event => {
                if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); send(); }
              }} />
            <div className="composer-tools">
              <label className="picker model-picker" title={modelLabel(settings)}>
                <select aria-label="Model provider" value={settings.provider} disabled={locked || !!voice.state} onChange={event => {
                  const provider = event.target.value as Provider;
                  setSettings({ ...defaults, show_image: settings.show_image, provider });
                  if (provider !== "demo") setSettingsOpen(true);
                }}>
                  {providers.map(([value, label]) => <option key={value} value={value}>{value === settings.provider ? modelLabel(settings) : label}</option>)}
                </select><ChevronDown size={12} />
              </label>
              <label className="picker target-picker" title={selected?.title}>
                <Monitor size={13} />
                <select aria-label="Target window" value={target} disabled={locked || !!voice.state} onChange={event => {
                  if (current.current) void stop();
                  perception.stop();
                  setTarget(event.target.value);
                }}>
                  <option value="">Choose window</option>
                  {windows.map(window => <option key={window.id} value={window.id}>{window.title}</option>)}
                </select><ChevronDown size={12} />
              </label>
              <button type="button" className="icon-button tool-button" title="Refresh windows" aria-label="Refresh windows" disabled={locked} onClick={() => void refresh()}><RefreshCw size={14} /></button>
              <button type="button" className="icon-button tool-button" title="Inspect target" aria-label="Inspect target" disabled={locked || !!voice.state || !target} onClick={() => setInspectionOpen(true)}><ScanLine size={15} /></button>
            </div>
            <div className="composer-actions">
              <div className="segments" role="group" aria-label="Mode">
                {modes.map(([value, label]) => <button key={value} type="button" aria-pressed={mode === value} disabled={locked || !!voice.state} onClick={() => {
                  if (current.current) void stop();
                  setMode(value);
                }}>{label}</button>)}
              </div>
              <div className="flex items-center gap-2">
                {mic}
                {locked ? <>
                  {!!draft.trim() && <button className="button secondary redirect-button" type="submit">Redirect</button>}
                  <button className="send-button stop-button" type="button" aria-label="Stop task" title="Stop task · Esc twice" onClick={() => void stop()}><Square size={15} fill="currentColor" /></button>
                </> : <button className="send-button" type="submit" aria-label={draft.trim() ? "Send message" : "Start Live listening"} disabled={!target || (!draft.trim() && !(isLive(settings.provider) && liveMic))}><ArrowUp size={19} strokeWidth={2.4} /></button>}
              </div>
            </div>
          </form>
          <div className="watch-control">
            {locked && isLive(settings.provider) && settings.share_image && <span><Eye size={13} /> Sharing selected window with Live</span>}
            {perception.frame && <img src={`data:image/jpeg;base64,${perception.frame}`} alt="Live preview of the selected window" />}
            <button type="button" aria-pressed={perception.enabled} disabled={!target} onClick={() => {
              if (perception.enabled) perception.stop();
              else { setNotice(""); perception.start(); }
            }} title="Preview the selected window locally; live frames are not sent to a provider">
              <Eye size={13} />
              {perception.frame ? "Watching locally" : perception.enabled ? "Starting preview…" : "Watch selected window"}
              {perception.enabled && <span> · Stop</span>}
            </button>
          </div>
          <div className="composer-hint"><span>{mode === "background" ? "Accessibility only. Every action asks first." : mode === "drive" ? "Risky actions ask first." : "Preview only. No input."}</span><button type="button" onClick={() => void stop()} title="Stop or clear the highlight · Ctrl+Shift+Backspace on Windows"><kbd>Esc</kbd> ×2 to stop</button></div>
        </footer>
        {(setupOpen || settingsOpen) && <SettingsDialog key={setupOpen ? "setup" : "settings"} settings={settings} setSettings={setSettings} theme={theme} setTheme={setTheme} target={target}
          close={() => { setSetupOpen(false); setSettingsOpen(false); }} startSetup={() => setSetupOpen(true)}
          setup={setupOpen ? { windows, select: setTarget, refresh: () => void refresh(), finish: () => {
            finishOnboarding(); setSetupOpen(false); setSettingsOpen(false);
          } } : undefined} />}
        {inspectionOpen && selected && <InspectionDialog key={target} target={target} title={selected.title} close={() => setInspectionOpen(false)} />}
      </>}
    </div>
  );
}
