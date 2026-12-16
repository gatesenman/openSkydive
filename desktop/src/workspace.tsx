import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, ChevronDown, CircleAlert, Eye, GripHorizontal, History, Maximize2, Mic, Minus, Monitor, RefreshCw, ScanLine, Settings2, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Conversation, Welcome } from "./conversation";
import { useFloatingWindow } from "./floating";
import { HistoryDialog } from "./history";
import { InspectionDialog } from "./inspection";
import { LanguageContext } from "./i18n";
import { localCommand, resolveLanguage } from "./locale";
import { translate } from "./messages";
import { usePerception } from "./perception";
import { PolicyDialog } from "./policy";
import type { Mode, Proposal, Status } from "./protocol";
import { SettingsDialog } from "./settings";
import { useVoice } from "./voice";
import { auditEntry, finishOnboarding, finishTurn, isLive, loadAudit, loadSettings, modelLabel, modes, needsOnboarding, providers, receiveUpdate, runsAutomatically, saveAudit, saveSettings, selectProvider, statusMessage, usesCompatibleSpeech, usesOfflineSpeech } from "./workspace-state";
import type { PanelUpdate, Provider, TargetWindow, Theme, Turn } from "./workspace-state";

const avatar = new URL("../icon.svg", import.meta.url).href;
const latencyStages = [
  ["speech_to_action", "PTT speech start → first action"],
  ["action_to_frame", "Action start → next frame"],
  ["frame_to_model", "Shared frame → planner response"],
] as const;
type LatencyStage = typeof latencyStages[number][0];

function VoiceMeter({ level }: { level: number }) {
  return <span className="voice-meter" aria-hidden="true">
    {[.35, .65, 1, .75, .5, .85, .4].map((weight, index) =>
      <i key={index} style={{ height: 3 + Math.min(level * 3, 1) * weight * 18 }} />)}
  </span>;
}

export function Workspace() {
  const [windows, setWindows] = useState<TargetWindow[]>([]);
  const [target, setTarget] = useState("");
  const [mode, setMode] = useState<Mode>("guide");
  const [draft, setDraft] = useState("");
  const [theme, setTheme] = useState<Theme>(() => localStorage.getItem("openSkydive.theme") === "light" ? "light" : "dark");
  const [settings, setSettings] = useState(loadSettings);
  const language = resolveLanguage(settings.language);
  const nativeSettings = { ...settings, language };
  const t = (source: string) => translate(language, source);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [setupOpen, setSetupOpen] = useState(needsOnboarding);
  const [inspectionOpen, setInspectionOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [policyOpen, setPolicyOpen] = useState(false);
  const [audit, setAudit] = useState(loadAudit);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [active, setActive] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [resumable, setResumable] = useState<{ id: string; target: string }>();
  const [liveMic, setLiveMic] = useState(false);
  const [textOpen, setTextOpen] = useState(false);
  const [liveLevel, setLiveLevel] = useState(0);
  const [liveTranscript, setLiveTranscript] = useState("");
  const [speaking, setSpeaking] = useState(false);
  const [replySpeaking, setReplySpeaking] = useState(false);
  const speechTimer = useRef<number | undefined>(undefined);
  const [voiceKey, setVoiceKey] = useState<"checking" | "ready" | "missing">("checking");
  const [notice, setNotice] = useState("");
  const [liveNotice, setLiveNotice] = useState("");
  const [latency, setLatency] = useState<Partial<Record<LatencyStage, number>>>({});
  const [latencyOpen, setLatencyOpen] = useState(false);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const chat = useRef<HTMLDivElement>(null);
  const current = useRef<{ id: string; revision: number; target: string; offlineSpoken?: boolean } | undefined>(undefined);
  const revision = useRef(0);
  const auditPending = useRef<Proposal | undefined>(undefined);
  const floating = useFloatingWindow();
  const perception = usePerception(target, setNotice);
  const selected = windows.find(window => window.id === target);
  const locked = !!active;
  const [offlineReady, setOfflineReady] = useState(false);
  const localSpeech = usesCompatibleSpeech(settings.provider) && /^https?:\/\/(?:localhost|127\.0\.0\.1|\[::1\])(?=[:/]|$)/i.test(settings.endpoint.trim());
  const offlineVoice = usesOfflineSpeech(settings.provider, voiceKey, localSpeech || isLive(settings.provider) && !!settings.endpoint.trim());
  const voiceChecking = voiceKey === "checking" && !offlineVoice && !localSpeech;
  const voice = useVoice(nativeSettings, (offlineVoice || !voiceChecking && usesCompatibleSpeech(settings.provider)) && !!selected && !settingsOpen && !setupOpen && !inspectionOpen && !historyOpen && !policyOpen, offlineVoice, offlineReady, text => { setDraft(text); setTextOpen(true); },
    (text, capture) => dispatch(text, capture), setNotice);
  const liveListening = locked && liveMic && isLive(settings.provider);
  const running = turns.find(turn => turn.id === active)?.steps.find(step => step.status === "running");
  const status = t(voice.state === "starting" ? "Starting mic" : voice.state === "transcribing" ? "Transcribing" : voice.state ? "Listening" : locked && liveMic && isLive(settings.provider) ? "Live mic on" : busy ? "Working" : locked ? "Review step" : perception.frame ? "Watching" : perception.enabled ? "Starting preview" : "Ready");
  useEffect(() => {
    let current = true;
    if (!settingsOpen && !setupOpen) void invoke<boolean>("offline_voice_status").then(
      value => { if (current) setOfflineReady(value); },
      () => { if (current) setOfflineReady(false); },
    );
    return () => { current = false; };
  }, [settingsOpen, setupOpen]);

  useEffect(() => {
    let disposed = false;
    setVoiceKey("checking");
    if (settingsOpen || setupOpen) return;
    void invoke<boolean>("provider_has_key", { settings: nativeSettings }).then(
      value => { if (!disposed) setVoiceKey(value ? "ready" : "missing"); },
      () => { if (!disposed) setVoiceKey("missing"); },
    );
    return () => { disposed = true; };
  }, [settings.provider, settings.endpoint, settingsOpen, setupOpen]);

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
    const subscription = listen<boolean>("task-stopped", ({ payload }) => {
      const run = current.current;
      current.current = undefined;
      revision.current++;
      setActive(undefined);
      setBusy(false);
      setLiveNotice("");
      setLiveMic(false);
      setLiveLevel(0);
      setSpeaking(false);
      window.clearTimeout(speechTimer.current);
      setResumable(previous => payload ? (run ?? previous) : undefined);
      perception.stop();
      if (run) edit(run.id, turn => finishTurn(turn, "stopped", statusMessage.stopped));
    });
    const liveErrors = listen<string>("live-audio-error", event => setNotice(event.payload));
    const liveNotices = listen<string>("live-notice", event => setLiveNotice(event.payload));
    const liveLevels = listen<number>("live-level", ({ payload }) => setLiveLevel(payload));
    const liveTranscripts = listen<string>("live-transcript", ({ payload }) => setLiveTranscript(payload));
    const liveSpeaking = listen("live-speaking", () => {
      setSpeaking(true);
      window.clearTimeout(speechTimer.current);
      speechTimer.current = window.setTimeout(() => setSpeaking(false), 550);
    });
    const latencySamples = listen<{ stage: LatencyStage; ms: number }>("task-latency", ({ payload }) =>
      setLatency(previous => ({ ...previous, [payload.stage]: payload.ms })));
    return () => {
      window.clearTimeout(speechTimer.current);
      for (const listener of [subscription, liveErrors, liveNotices, liveLevels, liveTranscripts, liveSpeaking, latencySamples]) void listener.then(unlisten => unlisten());
    };
  }, []);
  useEffect(() => { saveSettings(settings); }, [settings]);
  useEffect(() => { document.documentElement.lang = language; }, [language]);
  useEffect(() => { saveAudit(audit); }, [audit]);
  useEffect(() => { localStorage.setItem("openSkydive.theme", theme); }, [theme]);
  useEffect(() => { if (chat.current) chat.current.scrollTop = chat.current.scrollHeight; }, [turns, busy, floating.collapsed]);

  function edit(id: string, update: (turn: Turn) => Turn) {
    setTurns(existing => existing.map(turn => turn.id === id ? update(turn) : turn));
  }
  function recordAudit(status: Status) {
    if (!auditPending.current) return;
    const entry = auditEntry(auditPending.current, status);
    auditPending.current = undefined;
    if (entry) setAudit(previous => [entry, ...previous.filter(item => item.id !== entry.id)].slice(0, 100));
  }
  async function apply(run: { id: string; revision: number; offlineSpoken?: boolean }, update: PanelUpdate) {
    while (revision.current === run.revision) {
      const next = update;
      if (next.receipt) recordAudit(next.receipt.status);
      auditPending.current = next.proposal ?? undefined;
      edit(run.id, turn => receiveUpdate(turn, next));
      if (next.proposal && runsAutomatically(next.proposal)) {
        update = await invoke<PanelUpdate>("execute_automatic", { id: next.proposal.id });
      } else {
        if (!next.proposal?.needs_approval) {
          setActive(undefined);
          if (next.proposal?.mode === "drive" || next.proposal?.mode === "background" || !next.proposal) current.current = undefined;
        }
        if (next.status === "done" && next.note && settings.spoken_reply !== "off" &&
            (settings.spoken_reply !== "auto" || run.offlineSpoken) && (!voice.state || run.offlineSpoken)) {
          setReplySpeaking(true);
          void invoke("speak_reply", { settings: nativeSettings, text: t(next.note), provider: !run.offlineSpoken && settings.spoken_reply === "provider" })
            .catch(error => setNotice(String(error))).finally(() => setReplySpeaking(false));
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
        try { await invoke("stop", { discard: true }); } catch { /* the task may already be gone */ }
        if (revision.current === run.revision) setActive(undefined);
      }
    } finally { if (revision.current === run.revision) setBusy(false); }
  }

  function start(request: string, listenFirst = false, voiceCapture?: number, useLiveMic = liveMic) {
    if (!selected || !request.trim()) return;
    const previous = active;
    const id = String(++revision.current);
    const run = { id, revision: revision.current, target, offlineSpoken: voiceCapture !== undefined && offlineVoice };
    setResumable(undefined);
    auditPending.current = undefined;
    current.current = run;
    setDraft("");
    setNotice("");
    setLiveNotice("");
    if (listenFirst) setLiveTranscript("");
    setTurns(turns => [
      ...turns.map(turn => turn.id === previous
        ? finishTurn(turn, "stopped", "Redirected. Completed actions were not undone.")
        : turn),
      { id, request, target: selected.title, mode, steps: [] },
    ]);
    setActive(id);
    void perform(run, async () => {
      const update = await invoke<PanelUpdate>("propose", { request: { window: target, request, mode }, settings: nativeSettings, liveMic: useLiveMic, listenFirst, voiceCapture });
      await apply(run, update);
    });
  }

  function dispatch(text: string, capture?: number) {
    const command = localCommand(text);
    if (command === "stop") { setDraft(""); void stop(); }
    else if (command === "continue") {
      if (resumable?.target === target && !locked && !isLive(settings.provider)) continuation();
      else setNotice("No interrupted task can be continued.");
    }
    else if (text.trim()) start(text.trim(), false, capture);
    else if (isLive(settings.provider) && liveMic && !locked) start("Listen for my spoken instruction.", true);
  }

  function send() {
    if (selected) dispatch(draft);
  }

  function continuation() {
    if (!resumable || resumable.target !== target || locked || isLive(settings.provider)) return;
    const run = { ...resumable, revision: ++revision.current };
    current.current = run;
    auditPending.current = undefined;
    setResumable(undefined);
    setDraft("");
    setNotice("");
    edit(run.id, turn => ({ ...turn, result: undefined }));
    setActive(run.id);
    void perform(run, async () => {
      const update = await invoke<PanelUpdate>("continue_task", { settings: nativeSettings, target });
      await apply(run, update);
    });
  }

  function decide(id: string, accept: boolean) {
    const run = current.current;
    if (!run || busy) return;
    void perform(run, async () => {
      if (!accept) {
        await invoke("reject", { id });
        if (revision.current !== run.revision) return;
        recordAudit("denied");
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

  const needsVoiceSetup = offlineVoice && !offlineReady;
  function toggleVoice() {
    if (liveListening) { void stop(); return; }
    if (voice.state) { voice.finish(); return; }
    if (needsVoiceSetup) {
      if (floating.collapsed) void floating.toggle();
      setSettingsOpen(true);
      return;
    }
    if (voiceChecking) return;
    if (!selected) { setNotice("Choose a window before speaking."); return; }
    if (!offlineVoice && isLive(settings.provider)) {
      if (locked) {
        setLiveMic(true);
        void invoke("live_mute", { muted: false }).catch(error => setNotice(String(error)));
      } else {
        setLiveMic(true);
        start("Listen for my spoken instruction.", true, undefined, true);
      }
    } else voice.start();
  }
  const listening = !!voice.state && voice.state !== "transcribing" || liveListening;
  const transcript = !offlineVoice && isLive(settings.provider) ? liveTranscript : voice.transcript;
  const announcing = speaking || replySpeaking;
  const voiceAction = voice.state || liveListening ? "Stop listening" : needsVoiceSetup ? "Set up voice" : "Start listening";
  const voiceStatus = running
    ? ["type_text", "set_value"].includes(running.proposal.action.kind) ? "Typing…" : ["click", "double_click", "invoke"].includes(running.proposal.action.kind) ? "Clicking…" : "Acting…"
    : announcing ? "Speaking" : voice.state === "starting" ? "Starting mic" : listening ? "Listening" : voice.state === "transcribing" ? "Transcribing" : busy ? "Working" : "";
  function mic(compact = false) {
    return <button type="button" className={compact ? "voice-orb compact" : "voice-orb"} aria-label={t(voiceAction)}
      title={t(voiceAction)} aria-pressed={listening} disabled={voiceChecking && !listening} onClick={toggleVoice}><Mic size={compact ? 17 : 30} /></button>;
  }

  return (
    <LanguageContext.Provider value={language}>
    <div className={floating.collapsed ? "mini-wrap" : "shell"} data-theme={theme}>
      {floating.collapsed ? <section className="mini-pill" aria-label={t("openSkydive mini mode")} onPointerDown={event => {
        if (event.button === 0 && !(event.target as HTMLElement).closest("button")) floating.drag();
      }}>
        {mic(true)}
        <VoiceMeter level={listening ? liveListening ? liveLevel : voice.level : 0} />
        <div className="mini-caption" role="status">
          <strong>{status}</strong>
          <span>{selected?.title ?? "openSkydive"}</span>
        </div>
        <button type="button" className="icon-button" title={t("Stop or clear the highlight")} aria-label={t("Stop task")} onClick={() => void stop()}><Square size={13} fill="currentColor" /></button>
        <button type="button" className="icon-button" title={t("Open full chat")} aria-label={t("Expand from mini mode")} disabled={floating.moving} onClick={() => void floating.toggle()}><Maximize2 size={14} /></button>
      </section> : <>
        <header className="drag-strip" onPointerDown={event => {
          if (event.button === 0 && !(event.target as HTMLElement).closest("button")) floating.drag();
        }}>
          <img src={avatar} alt="" /><strong>openSkydive</strong>
          <span className="drag-handle"><GripHorizontal size={18} /></span>
          <span className="session-status" title={status}><span className="live-dot" data-busy={busy} />{status}</span>
          <button type="button" className="icon-button" aria-label={t("Action history")} disabled={locked} onClick={() => setHistoryOpen(true)}><History size={16} /></button>
          <button type="button" className="icon-button" aria-label={t("Settings")} disabled={locked} onClick={() => setSettingsOpen(true)}><Settings2 size={17} /></button>
          <button type="button" className="icon-button" aria-label={t("Switch to mini mode")} title={t("Mini mode")} disabled={floating.moving} onClick={() => void floating.toggle()}><Minus size={17} /></button>
        </header>
        <section className="voice-home" data-active={listening}>
          {!turns.length && <h1>{t("Control your computer by voice")}</h1>}
          <div className="voice-controls">
            {mic()}
            <VoiceMeter level={listening ? liveListening ? liveLevel : voice.level : 0} />
          </div>
          <div className="voice-feedback" role="status">
            <strong>{t(voiceStatus || voiceAction)}{running && selected ? ` · ${running.element || selected.title}` : ""}</strong>
            {!running && selected && <span className="voice-target" title={selected.title}>{selected.title}</span>}
            {announcing && <span>{t(liveListening ? "Speak to interrupt" : "Hold Ctrl+Space to interrupt")}</span>}
            {transcript && <span className="voice-transcript" aria-label={t("Voice transcript")}>{transcript}</span>}
          </div>
          {!listening && !running && !announcing && <small>{t(needsVoiceSetup ? "Download the offline voice model in Settings." : offlineVoice ? "Offline voice · Click the mic or hold Ctrl+Space on Windows." : isLive(settings.provider) ? "Click the mic for a live conversation." : "Hold to talk · Ctrl+Space on Windows")}</small>}
        </section>
        <main className="chat" ref={chat}>
          {!turns.length && settings.provider === "demo" && <Welcome target={selected?.title} demo suggest={request => { setDraft(request); setTextOpen(true); requestAnimationFrame(() => textarea.current?.focus()); }} />}
          {turns.map(turn => <Conversation key={turn.id} turn={turn} busy={busy && active === turn.id} active={active === turn.id} decide={decide} />)}
        </main>
        <footer className="composer-wrap">
          {resumable?.target === target && !locked && !isLive(settings.provider) &&
            <button type="button" className="button secondary" onClick={continuation}>{t("Continue interrupted task")}</button>}
          <details open={latencyOpen} onToggle={event => setLatencyOpen(event.currentTarget.open)} className="latency-panel">
            <summary>{t("Latency")}</summary>
            <dl aria-label={t("Latest latency samples")}>
              {latencyStages.map(([stage, label]) => <div key={stage}>
                <dt>{t(label)}</dt><dd>{latency[stage] === undefined ? t("Not measured") : `${latency[stage]} ms`}</dd>
              </div>)}
            </dl>
          </details>
          {notice && <div className="notice" role="status"><CircleAlert size={13} /> {t(notice)}
            {/mic|audio capture/i.test(notice) && <button type="button" className="button secondary" onClick={() => {
              void invoke("open_microphone_privacy").catch(error => setNotice(String(error)));
            }}>{t("Microphone permissions")}</button>}
          </div>}
          {liveNotice && <p className="notice" role="status">{t("Live assistant:")} {t(liveNotice)}</p>}
          <form className="composer" onSubmit={event => { event.preventDefault(); send(); }}>
            <button type="button" className="text-toggle" aria-expanded={textOpen} onClick={() => {
              if (!textOpen) requestAnimationFrame(() => textarea.current?.focus());
              setTextOpen(!textOpen);
            }}><ChevronDown size={13} />{t("Type instead")}</button>
            {textOpen && <textarea ref={textarea} aria-label={t("Message")} rows={2} placeholder={t(locked ? "Change direction…" : "Ask me to do something…")} maxLength={2000} value={draft}
              onChange={event => setDraft(event.target.value)} onKeyDown={event => {
                if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); send(); }
              }} />}
            <div className="composer-tools">
              <label className="picker model-picker" title={t(modelLabel(settings))}>
                <select aria-label={t("Model provider")} value={settings.provider} disabled={locked || !!voice.state} onChange={event => {
                  const provider = event.target.value as Provider;
                  setSettings(selectProvider(settings, provider));
                  if (provider !== "demo") setSettingsOpen(true);
                }}>
                  {providers.map(([value, label]) => <option key={value} value={value}>{t(value === settings.provider ? modelLabel(settings) : label)}</option>)}
                </select><ChevronDown size={12} />
              </label>
              <label className="picker target-picker" title={selected?.title}>
                <Monitor size={13} />
                <select aria-label={t("Target window")} value={target} disabled={locked || !!voice.state} onChange={event => {
                  if (current.current) void stop();
                  perception.stop();
                  setTarget(event.target.value);
                }}>
                  <option value="">{t("Choose window")}</option>
                  {windows.map(window => <option key={window.id} value={window.id}>{window.title}</option>)}
                </select><ChevronDown size={12} />
              </label>
              <button type="button" className="icon-button tool-button" title={t("Refresh windows")} aria-label={t("Refresh windows")} disabled={locked} onClick={() => void refresh()}><RefreshCw size={14} /></button>
              <button type="button" className="icon-button tool-button" title={t("Inspect target")} aria-label={t("Inspect target")} disabled={locked || !!voice.state || !target} onClick={() => setInspectionOpen(true)}><ScanLine size={15} /></button>
            </div>
            <div className="composer-actions">
              <div className="segments" role="group" aria-label={t("Mode")}>
                {modes.map(([value, label]) => <button key={value} type="button" aria-pressed={mode === value} disabled={locked || !!voice.state} onClick={() => {
                  if (current.current) void stop();
                  setMode(value);
                }}>{t(label)}</button>)}
              </div>
              <div className="flex items-center gap-2">
                {locked ? <>
                  {!!draft.trim() && <button className="button secondary redirect-button" type="submit">{t("Redirect")}</button>}
                  <button className="send-button stop-button" type="button" aria-label={t("Stop task")} title={t("Stop task · Esc twice")} onClick={() => void stop()}><Square size={15} fill="currentColor" /></button>
                </> : textOpen && <button className="send-button" type="submit" aria-label={t("Send message")} disabled={!target || !draft.trim()}><ArrowUp size={19} strokeWidth={2.4} /></button>}
              </div>
            </div>
          </form>
          <div className="watch-control">
            {locked && isLive(settings.provider) && settings.share_image && <span><Eye size={13} /> {t("Sharing selected window with Live")}</span>}
            {perception.frame && <img src={`data:image/jpeg;base64,${perception.frame}`} alt={t("Live preview of the selected window")} />}
            <button type="button" aria-pressed={perception.enabled} disabled={!target} onClick={() => {
              if (perception.enabled) perception.stop();
              else { setNotice(""); perception.start(); }
            }} title={t("Preview the selected window locally; live frames are not sent to a provider")}>
              <Eye size={13} />
              {t(perception.frame ? "Watching locally" : perception.enabled ? "Starting preview…" : "Watch selected window")}
              {perception.enabled && <span> · {t("Stop")}</span>}
            </button>
          </div>
          <div className="composer-hint"><span>{t(mode === "background" ? "Accessibility only. Every action asks first." : mode === "drive" ? "Risky actions ask first." : "Preview only. No input.")}</span><button type="button" onClick={() => void stop()} title={t("Stop or clear the highlight · Ctrl+Shift+Backspace on Windows")}><kbd>Esc</kbd> {t("×2 to stop")}</button></div>
        </footer>
        {(setupOpen || settingsOpen) && <SettingsDialog key={setupOpen ? "setup" : "settings"} settings={settings} setSettings={setSettings} theme={theme} setTheme={setTheme} target={target}
          close={() => { setSetupOpen(false); setSettingsOpen(false); }} startSetup={() => setSetupOpen(true)}
          openPolicy={() => { setSettingsOpen(false); setPolicyOpen(true); }}
          setup={setupOpen ? { windows, select: setTarget, refresh: () => void refresh(), finish: () => {
            finishOnboarding(); setSetupOpen(false); setSettingsOpen(false);
          } } : undefined} />}
        {inspectionOpen && selected && <InspectionDialog key={target} target={target} title={selected.title} close={() => setInspectionOpen(false)} />}
        {historyOpen && <HistoryDialog entries={audit} close={() => setHistoryOpen(false)} clear={() => setAudit([])} />}
        {policyOpen && <PolicyDialog target={target} close={() => setPolicyOpen(false)} />}
      </>}
    </div>
    </LanguageContext.Provider>
  );
}
