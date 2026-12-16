import { invoke } from "@tauri-apps/api/core";
import { Bot, LockKeyhole, Moon, Settings2, Shield, Sun, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "./i18n";
import { resolveLanguage, type LanguagePreference } from "./locale";
import { defaults, isLive, onboardingSteps, providers, type Provider, type Settings, type TargetWindow, type Theme } from "./workspace-state";

const avatar = new URL("../icon.svg", import.meta.url).href;

export function SettingsDialog({ settings, setSettings, theme, setTheme, target, close, setup, startSetup, openPolicy }: {
  settings: Settings; setSettings: (settings: Settings) => void;
  theme: Theme; setTheme: (theme: Theme) => void; target: string; close: () => void;
  setup?: { windows: TargetWindow[]; select: (id: string) => void; refresh: () => void; finish: () => void };
  startSetup: () => void;
  openPolicy: () => void;
}) {
  const t = useTranslation();
  const dialog = useRef<HTMLDialogElement>(null);
  const [secret, setSecret] = useState("");
  const [notice, setNotice] = useState("");
  const [saving, setSaving] = useState(false);
  const [readiness, setReadiness] = useState<{ desktop: string; microphone: string }>();
  const [checking, setChecking] = useState(false);
  const [remediation, setRemediation] = useState("");
  const [step, setStep] = useState(0);
  const [localTest, setLocalTest] = useState<{ target: string; message: string }>();
  const [testing, setTesting] = useState(false);
  const show = (index: number) => !setup || step === index;

  useEffect(() => { dialog.current?.showModal(); }, []);

  async function saveKey(key: string) {
    setSaving(true);
    try {
      await invoke("save_key", { settings: { ...settings, language: resolveLanguage(settings.language) }, key });
      setSecret("");
      setNotice(key ? "Key saved in the OS keychain." : "Key removed from the OS keychain.");
    } catch (error) { setNotice(String(error)); }
    finally { setSaving(false); }
  }

  async function checkReadiness() {
    setChecking(true);
    const [desktop, microphone] = await Promise.allSettled([
      target ? invoke<number>("reobserve", { target }) : Promise.resolve(null),
      invoke<boolean>("check_microphone"),
    ]);
    setReadiness({
      desktop: desktop.status === "rejected"
        ? t("Desktop access unavailable. Open or restore the target, refresh windows, and select it again. Choose a non-elevated app on Windows.")
        : desktop.value === null
          ? t("Select a window to check accessibility.")
          : t("Desktop access ready: {count} accessible elements found.", { count: desktop.value }),
      microphone: microphone.status === "fulfilled" && microphone.value
        ? t("Default microphone found. Capture permission is checked when you start listening.")
        : t("No usable default microphone found. Connect one and check system microphone permissions."),
    });
    setChecking(false);
  }

  async function testLocally() {
    setTesting(true);
    try {
      const count = await invoke<number>("reobserve", { target });
      setLocalTest({ target, message: t("Local test complete: {count} accessible elements found. No input or provider request was sent.", { count }) });
    } catch {
      setLocalTest({ target, message: "Local test could not read the window. Restore or select another window and try again." });
    } finally { setTesting(false); }
  }

  return (
    <dialog ref={dialog} className="settings-dialog" aria-labelledby="settings-title" onCancel={event => { event.preventDefault(); close(); }}
      onClick={event => { if (event.target === event.currentTarget) close(); }}>
      <div className="settings-inner">
        <header className="settings-header">
          <div className="settings-icon">{setup ? <img src={avatar} alt="" width={29} height={29} /> : <Settings2 size={20} />}</div>
          <div className="grow"><h2 id="settings-title">{setup ? t("Set up openSkydive") : t("Settings")}</h2>
            <p>{setup ? t("Step {number} of {total}: {title}", { number: step + 1, total: onboardingSteps.length, title: t(onboardingSteps[step]) }) : t("Make this workspace yours.")}</p>
          </div>
          <button type="button" className="icon-button" aria-label={setup ? t("Set up later") : t("Close settings")} onClick={close}><X size={19} /></button>
        </header>
        <div className="settings-body">
          <section className="settings-section" hidden={!show(0)}>
            <label htmlFor="language">{t("Language")}</label>
            <select className="field" id="language" value={settings.language} onChange={event =>
              setSettings({ ...settings, language: event.target.value as LanguagePreference })}>
              <option value="system">{t("System default")}</option>
              <option value="en">English</option>
              <option value="zh-CN">简体中文</option>
              <option value="ja">日本語</option>
              <option value="ko">한국어</option>
            </select>
            <h3>{t("Setup and permissions")}</h3>
            <p>{t("Start with Offline demo, select a window, and try Guide or Dry-run before enabling actions. Voice and provider sharing are optional.")}</p>
            {setup && <div className="grid gap-2">
              <label htmlFor="setup-target">{t("Setup target")}</label>
              <select className="field" id="setup-target" value={target} onChange={event => {
                setReadiness(undefined);
                setup.select(event.target.value);
              }}>
                <option value="">{t("Choose a window")}</option>
                {setup.windows.map(window => <option key={window.id} value={window.id}>{window.title}</option>)}
              </select>
              <button type="button" className="button secondary justify-self-start" onClick={setup.refresh}>{t("Refresh windows")}</button>
            </div>}
            <div className="flex flex-wrap gap-2">
              <button type="button" className="button secondary" disabled={checking} onClick={() => void checkReadiness()}>{t("Check readiness")}</button>
              <button type="button" className="button secondary" onClick={() => {
                setRemediation("");
                void invoke("open_microphone_privacy").catch(error => setRemediation(String(error)));
              }}>{t("Microphone permissions")}</button>
            </div>
            {readiness && <div role="status"><p>{readiness.desktop}</p><p>{readiness.microphone}</p></div>}
            {remediation && <p role="status">{t(remediation)}</p>}
            {!setup && <div className="key-row">
              <button type="button" className="button secondary" onClick={startSetup}>{t("Open setup wizard")}</button>
              <button type="button" className="button secondary" onClick={openPolicy}>{t("Safety policy")}</button>
            </div>}
          </section>
          {!setup && <section className="settings-section">
            <h3><Sun size={17} />{t("Appearance")}</h3>
            <div className="theme-options" role="group" aria-label={t("Theme")}>
              {([[Moon, "dark", t("Dark")], [Sun, "light", t("Light")]] as const).map(([Icon, value, label]) =>
                <button key={value} type="button" className="button secondary" aria-pressed={theme === value} onClick={() => setTheme(value)}>
                  <Icon size={15} /> {label}
                </button>,
              )}
            </div>
          </section>}
          <section className="settings-section" hidden={!show(1)}>
            <h3><Bot size={17} />{t("Model provider")}</h3>
            <fieldset disabled={saving} className="grid gap-3">
              <label htmlFor="provider">{t("Provider")}</label>
              <select className="field" id="provider" value={settings.provider} onChange={event => {
                setSecret(""); setNotice("");
                setSettings({ ...defaults, show_image: settings.show_image, language: settings.language, provider: event.target.value as Provider });
              }}>
                {providers.map(([value, label]) => <option key={value} value={value}>{t(label)}</option>)}
              </select>
              {settings.provider === "demo" ? <p>{t("The offline demo runs locally and doesn’t need an API key.")}</p> : <>
                <label htmlFor="model">{t("Model name")}</label>
                <input className="field" id="model" value={settings.model} onChange={event => setSettings({ ...settings, model: event.target.value })} />
                <label htmlFor="endpoint">{t(isLive(settings.provider) ? "WebSocket URL" : "Base URL")} <span className="muted">{t("(optional)")}</span></label>
                <input className="field" id="endpoint" value={settings.endpoint} placeholder={t("Use provider default")} onChange={event => {
                  setSecret(""); setNotice(""); setSettings({ ...settings, endpoint: event.target.value });
                }} />
                <label htmlFor="key"><LockKeyhole size={13} />{t("API key")}</label>
                <div className="key-row">
                  <input className="field" id="key" type="password" autoComplete="off" placeholder={t("Stored in the OS keychain")} value={secret} onChange={event => setSecret(event.target.value)} />
                  <button type="button" className="button secondary" disabled={!secret} onClick={() => void saveKey(secret)}>{t("Save key")}</button>
                  <button type="button" className="button ghost" onClick={() => void saveKey("")}>{t("Remove key")}</button>
                </div>
                {notice && <p role="status">{t(notice)}</p>}
              </>}
            </fieldset>
          </section>
          <section className="settings-section" hidden={!show(2)}>
            <h3><Shield size={17} />{t("Privacy")}</h3>
            <label className="switch-row"><span><strong>{t("Show observation thumbnails")}</strong><small>{t("Capture the selected window for this chat. Images aren’t saved to history.")}</small></span>
              <input type="checkbox" checked={settings.show_image} onChange={event => setSettings({ ...settings, show_image: event.target.checked })} />
            </label>
            {settings.provider !== "demo" && <>
              <label className="switch-row"><span><strong>{t("Share screenshots with the provider")}</strong><small>{t(isLive(settings.provider) ? "Continuously send changed images of the selected window during a Live task." : "Separately allow the provider to receive an image of the selected window.")}</small></span>
                <input type="checkbox" checked={settings.share_image} onChange={event => setSettings({ ...settings, share_image: event.target.checked })} />
              </label>
            </>}
            <h4>{t("What leaves this device")}</h4>
            <p>{settings.provider === "demo"
              ? t("Offline demo does not send requests, window data, or audio to a model provider.")
              : t("The configured provider receives your requests, selected-window accessibility labels and values, and prior step results. It receives window images only when you enable screenshot sharing.")}</p>
            {settings.provider === "open_ai" && <p>{t("Holding the mic sends audio for transcription. If you choose provider speech, reply text is sent for synthesis.")}</p>}
            {isLive(settings.provider) && <p>{t("Unmuting the mic during a Live task streams audio to the configured provider. Local preview and local speech do not send images or audio.")}</p>}
            <p>{t("API keys are stored in the OS keychain and used to authenticate requests to the configured endpoint.")}</p>
          </section>
          {setup && step === 3 && <section className="settings-section">
            <h3>{t("Test your selected window")}</h3>
            <p>{t("This test reads accessibility metadata locally. It does not capture screenshots, send input, or validate a provider key.")}</p>
            <button type="button" className="button secondary" disabled={!target || testing} onClick={() => void testLocally()}>{t("Run local test")}</button>
            {!target && <p>{t("Go back to Permissions to select a window, or finish setup and test later.")}</p>}
            {localTest?.target === target && <p role="status">{t(localTest.message)}</p>}
          </section>}
          {!setup && <section className="settings-section">
            <h3>{t("Voice")}</h3>
            <p>{t("Hold Ctrl+Space on Windows or hold the microphone button. Audio is sent to the selected OpenAI-compatible endpoint while you speak; short pauses and release end capture.")}</p>
            <label htmlFor="spoken-reply">{t("Spoken replies")}</label>
            <select className="field" id="spoken-reply" value={settings.spoken_reply} onChange={event =>
              setSettings({ ...settings, spoken_reply: event.target.value as Settings["spoken_reply"] })}>
              <option value="off">{t("Off")}</option>
              <option value="local">{t("Local · Windows speech")}</option>
              {settings.provider === "open_ai" && <option value="provider">{t("OpenAI-compatible speech provider")}</option>}
            </select>
          </section>}
        </div>
        <footer className="settings-footer">{setup ? <>
          <button type="button" className="button secondary" disabled={step === 0 || saving || testing} onClick={() => setStep(step - 1)}>{t("Back")}</button>
          <button type="button" className="button primary" disabled={saving || checking || testing}
            onClick={step === onboardingSteps.length - 1 ? setup.finish : () => setStep(step + 1)}>
            {step === onboardingSteps.length - 1 ? t("Finish setup") : t("Continue")}
          </button>
        </> : <><span>{t("Preferences are saved on this device.")}</span><button type="button" className="button primary" onClick={close}>{t("Done")}</button></>}</footer>
      </div>
    </dialog>
  );
}
