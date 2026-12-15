import { invoke } from "@tauri-apps/api/core";
import { Bot, LockKeyhole, Moon, Settings2, Shield, Sun, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { defaults, isLive, providers, type Provider, type Settings, type Theme } from "./workspace-state";

export function SettingsDialog({ settings, setSettings, theme, setTheme, close }: {
  settings: Settings; setSettings: (settings: Settings) => void;
  theme: Theme; setTheme: (theme: Theme) => void; close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [secret, setSecret] = useState("");
  const [notice, setNotice] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => { dialog.current?.showModal(); }, []);

  async function saveKey(key: string) {
    setSaving(true);
    try {
      await invoke("save_key", { settings, key });
      setSecret("");
      setNotice(key ? "Key saved in the OS keychain." : "Key removed from the OS keychain.");
    } catch (error) { setNotice(String(error)); }
    finally { setSaving(false); }
  }

  return (
    <dialog ref={dialog} className="settings-dialog" aria-labelledby="settings-title" onCancel={event => { event.preventDefault(); close(); }}
      onClick={event => { if (event.target === event.currentTarget) close(); }}>
      <div className="settings-inner">
        <header className="settings-header">
          <div className="settings-icon"><Settings2 size={20} /></div>
          <div className="grow"><h2 id="settings-title">Settings</h2><p>Make this workspace yours.</p></div>
          <button type="button" className="icon-button" aria-label="Close settings" onClick={close}><X size={19} /></button>
        </header>
        <div className="settings-body">
          <section className="settings-section">
            <h3><Sun size={17} /> Appearance</h3>
            <div className="theme-options" role="group" aria-label="Theme">
              {([[Moon, "dark", "Dark"], [Sun, "light", "Light"]] as const).map(([Icon, value, label]) =>
                <button key={value} type="button" className="button secondary" aria-pressed={theme === value} onClick={() => setTheme(value)}>
                  <Icon size={15} /> {label}
                </button>,
              )}
            </div>
          </section>
          <section className="settings-section">
            <h3><Bot size={17} /> Model provider</h3>
            <fieldset disabled={saving} className="grid gap-3">
              <label htmlFor="provider">Provider</label>
              <select className="field" id="provider" value={settings.provider} onChange={event => {
                setSecret(""); setNotice("");
                setSettings({ ...defaults, show_image: settings.show_image, provider: event.target.value as Provider });
              }}>
                {providers.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
              </select>
              {settings.provider === "demo" ? <p>The offline demo runs locally and doesn’t need an API key.</p> : <>
                <label htmlFor="model">Model name</label>
                <input className="field" id="model" value={settings.model} onChange={event => setSettings({ ...settings, model: event.target.value })} />
                <label htmlFor="endpoint">{isLive(settings.provider) ? "WebSocket URL" : "Base URL"} <span className="muted">(optional)</span></label>
                <input className="field" id="endpoint" value={settings.endpoint} placeholder="Use provider default" onChange={event => {
                  setSecret(""); setNotice(""); setSettings({ ...settings, endpoint: event.target.value });
                }} />
                <label htmlFor="key"><LockKeyhole size={13} /> API key</label>
                <div className="key-row">
                  <input className="field" id="key" type="password" autoComplete="off" placeholder="Stored in the OS keychain" value={secret} onChange={event => setSecret(event.target.value)} />
                  <button type="button" className="button secondary" disabled={!secret} onClick={() => void saveKey(secret)}>Save key</button>
                  <button type="button" className="button ghost" onClick={() => void saveKey("")}>Remove key</button>
                </div>
                {notice && <p role="status">{notice}</p>}
              </>}
            </fieldset>
          </section>
          <section className="settings-section">
            <h3><Shield size={17} /> Privacy</h3>
            <label className="switch-row"><span><strong>Show observation thumbnails</strong><small>Capture the selected window for this chat. Images aren’t saved to history.</small></span>
              <input type="checkbox" checked={settings.show_image} onChange={event => setSettings({ ...settings, show_image: event.target.checked })} />
            </label>
            {settings.provider !== "demo" && <>
              <label className="switch-row"><span><strong>Share screenshots with the provider</strong><small>{isLive(settings.provider) ? "Continuously send changed images of the selected window during a Live task." : "Separately allow the provider to receive an image of the selected window."}</small></span>
                <input type="checkbox" checked={settings.share_image} onChange={event => setSettings({ ...settings, share_image: event.target.checked })} />
              </label>
              <p>Cloud planners receive your request and the selected window’s accessibility labels and values.</p>
            </>}
          </section>
          <section className="settings-section">
            <h3>Voice</h3>
            <p>Hold Ctrl+Space on Windows or hold the microphone button. Audio is sent to the selected OpenAI-compatible endpoint while you speak; short pauses and release end capture.</p>
            <label htmlFor="spoken-reply">Spoken replies</label>
            <select className="field" id="spoken-reply" value={settings.spoken_reply} onChange={event =>
              setSettings({ ...settings, spoken_reply: event.target.value as Settings["spoken_reply"] })}>
              <option value="off">Off</option>
              <option value="local">Local · Windows speech</option>
              {settings.provider === "open_ai" && <option value="provider">OpenAI-compatible speech provider</option>}
            </select>
          </section>
        </div>
        <footer className="settings-footer"><span>Preferences are saved on this device.</span><button type="button" className="button primary" onClick={close}>Done</button></footer>
      </div>
    </dialog>
  );
}
