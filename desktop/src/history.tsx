import { invoke } from "@tauri-apps/api/core";
import { History, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { AuditEntry } from "./workspace-state";

export function HistoryDialog({ entries, close, clear }: { entries: AuditEntry[]; close: () => void; clear: () => void }) {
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
        <div className="grow"><h2 id="history-title">Action history</h2><p>Stored on this device only.</p></div>
        <button type="button" className="icon-button" aria-label="Close history" onClick={close}><X size={19} /></button>
      </header>
      <div className="settings-body">
        <section className="settings-section">
          <p>Shows the last 100 action receipts. No requests, typed text, or screenshots are stored here. Replay only highlights a control that still exists in its original window.</p>
          {notice && <p role="status">{notice}</p>}
          {entries.length === 0 && <p>No recorded actions yet.</p>}
        </section>
        {entries.map(entry => <section className="settings-section" key={entry.id}>
          <h3>{entry.verb.replaceAll("_", " ")} · {entry.status}</h3>
          <p><time dateTime={new Date(entry.time).toISOString()}>{new Date(entry.time).toLocaleString()}</time></p>
          {entry.element && <button type="button" className="button secondary" onClick={() => void replay(entry)}>Re-highlight target</button>}
        </section>)}
      </div>
      <footer className="settings-footer"><button type="button" className="button secondary" disabled={!entries.length} onClick={clear}>Clear history</button>
        <button type="button" className="button primary" onClick={close}>Done</button></footer>
    </div>
  </dialog>;
}
