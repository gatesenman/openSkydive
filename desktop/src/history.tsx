import { invoke } from "@tauri-apps/api/core";
import { History, X } from "lucide-react";
import { useContext, useEffect, useRef, useState } from "react";
import { LanguageContext, useTranslation } from "./i18n";
import type { AuditEntry } from "./workspace-state";

export function HistoryDialog({ entries, close, clear }: { entries: AuditEntry[]; close: () => void; clear: () => void }) {
  const t = useTranslation();
  const language = useContext(LanguageContext);
  const dialog = useRef<HTMLDialogElement>(null);
  const [notice, setNotice] = useState("");
  useEffect(() => { dialog.current?.showModal(); }, []);

  async function replay(entry: AuditEntry) {
    setNotice("");
    try {
      await invoke("replay_highlight", { target: entry.window, element: entry.element });
      close();
    } catch {
      setNotice("The original window or control is no longer available.");
    }
  }

  return <dialog ref={dialog} className="settings-dialog" aria-labelledby="history-title" onCancel={event => { event.preventDefault(); close(); }}>
    <div className="settings-inner">
      <header className="settings-header">
        <span className="settings-icon"><History size={18} /></span>
        <div className="grow"><h2 id="history-title">{t("Action history")}</h2><p>{t("Stored on this device only.")}</p></div>
        <button type="button" className="icon-button" aria-label={t("Close history")} onClick={close}><X size={19} /></button>
      </header>
      <div className="settings-body">
        <section className="settings-section">
          <p>{t("Shows the last 100 action receipts. No requests, typed text, or screenshots are stored here. Replay only highlights a control that still exists in its original window.")}</p>
          {notice && <p role="status">{t(notice)}</p>}
          {entries.length === 0 && <p>{t("No recorded actions yet.")}</p>}
        </section>
        {entries.map(entry => <section className="settings-section" key={entry.id}>
          <h3>{t(entry.verb.replaceAll("_", " "))} · {language === "en" ? entry.status : t(entry.status[0].toUpperCase() + entry.status.slice(1))}</h3>
          <p><time dateTime={new Date(entry.time).toISOString()}>{new Date(entry.time).toLocaleString(language)}</time></p>
          {entry.element && <button type="button" className="button secondary" onClick={() => void replay(entry)}>{t("Re-highlight target")}</button>}
        </section>)}
      </div>
      <footer className="settings-footer"><button type="button" className="button secondary" disabled={!entries.length} onClick={clear}>{t("Clear history")}</button>
        <button type="button" className="button primary" onClick={close}>{t("Done")}</button></footer>
    </div>
  </dialog>;
}
