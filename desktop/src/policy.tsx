import { invoke } from "@tauri-apps/api/core";
import { Shield, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "./i18n";

const verbs = ["type_text", "set_value", "click", "invoke", "double_click", "key_chord", "scroll", "select", "expand", "focus_window", "launch_app"] as const;
const choices = [["default", "Use default"], ["always_ask", "Always ask"], ["auto", "Auto when locally safe"], ["deny", "Deny"]] as const;
type Verb = typeof verbs[number];
type Choice = typeof choices[number][0];
type Policy = { application: string; rules: Partial<Record<Verb, Choice>> };

export function PolicyDialog({ target, close }: { target: string; close: () => void }) {
  const t = useTranslation();
  const dialog = useRef<HTMLDialogElement>(null);
  const [policy, setPolicy] = useState<Policy>();
  const [verb, setVerb] = useState<Verb>("type_text");
  const [choice, setChoice] = useState<Choice>("default");
  const [notice, setNotice] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    dialog.current?.showModal();
    if (!target) return;
    let active = true;
    void invoke<Policy>("application_policy", { target }).then(value => {
      if (active) { setPolicy(value); setChoice(value.rules.type_text ?? "default"); }
    }).catch(() => { if (active) setNotice("Could not load the selected app’s safety policy."); });
    return () => { active = false; };
  }, [target]);

  async function save() {
    setSaving(true);
    setNotice("");
    try {
      await invoke("set_application_policy", { target, verb, choice });
      setPolicy(previous => previous && ({ ...previous, rules: { ...previous.rules, [verb]: choice } }));
      setNotice(t("Safety rule saved."));
    } catch { setNotice(t("Could not save the safety rule.")); }
    finally { setSaving(false); }
  }

  return <dialog ref={dialog} className="settings-dialog" aria-labelledby="policy-title" onCancel={event => { event.preventDefault(); close(); }}>
    <div className="settings-inner">
      <header className="settings-header">
        <span className="settings-icon"><Shield size={18} /></span>
        <div className="grow"><h2 id="policy-title">{t("Safety policy")}</h2><p>{t("Local rules for each app and action.")}</p></div>
        <button type="button" className="icon-button" aria-label={t("Close safety policy")} onClick={close}><X size={19} /></button>
      </header>
      <div className="settings-body">
        <section className="settings-section grid gap-2">
          <p>{policy ? t("Selected app: {app}", { app: policy.application }) : target ? t("Reading app identity…") : t("Select a window to edit its app’s safety rules.")}</p>
          <p>{t("Auto never bypasses required native confirmation. Background still requires approval, and Guide and Dry-run never send input.")}</p>
          {policy && <>
            <label htmlFor="policy-verb">{t("Action verb")}</label>
            <select id="policy-verb" className="field" value={verb} disabled={saving} onChange={event => {
              const next = event.target.value as Verb;
              setVerb(next); setChoice(policy.rules[next] ?? "default"); setNotice("");
            }}>
              {verbs.map(value => <option key={value} value={value}>{t(value.replaceAll("_", " "))}</option>)}
            </select>
            <label htmlFor="policy-choice">{t("Safety rule")}</label>
            <select id="policy-choice" className="field" value={choice} disabled={saving} onChange={event => setChoice(event.target.value as Choice)}>
              {choices.map(([value, label]) => <option key={value} value={value}>{t(label)}</option>)}
            </select>
            <button type="button" className="button secondary justify-self-start" disabled={saving} onClick={() => void save()}>{t("Save safety rule")}</button>
          </>}
          {notice && <p role="status">{t(notice)}</p>}
        </section>
      </div>
      <footer className="settings-footer"><span>{t("Stored on this device.")}</span><button type="button" className="button primary" onClick={close}>{t("Done")}</button></footer>
    </div>
  </dialog>;
}
