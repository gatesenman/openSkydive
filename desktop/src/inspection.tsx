import { invoke } from "@tauri-apps/api/core";
import { ScanLine, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Rect } from "./protocol";

type Inspection = {
  width: number; height: number; elements: {
    id: string; parent: string | null; role: string; label: string;
    enabled: boolean; editable: boolean; rect: Rect;
  }[];
};

export function InspectionDialog({ target, title, close }: { target: string; title: string; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [result, setResult] = useState<Inspection>();
  const [failure, setFailure] = useState("");
  const [refresh, setRefresh] = useState(0);

  useEffect(() => { dialog.current?.showModal(); }, []);
  useEffect(() => {
    let current = true;
    setResult(undefined);
    setFailure("");
    void invoke<Inspection>("inspect_target", { target }).then(
      value => { if (current) setResult(value); },
      error => { if (current) setFailure(String(error)); },
    );
    return () => { current = false; };
  }, [target, refresh]);

  return <dialog ref={dialog} className="settings-dialog" aria-labelledby="inspection-title"
    onCancel={event => { event.preventDefault(); close(); }}
    onClick={event => { if (event.target === event.currentTarget) close(); }}>
    <div className="settings-inner">
      <header className="settings-header">
        <div className="settings-icon"><ScanLine size={20} /></div>
        <div className="grow"><h2 id="inspection-title">Inspect selected window</h2><p>{title}</p></div>
        <button type="button" className="icon-button" aria-label="Close inspection" onClick={close}><X size={19} /></button>
      </header>
      <div className="settings-body">
        <section className="settings-section">
          <p>Read locally. Screenshots and edit values are not included.</p>
          <p role="status">{failure || (result ? `${result.elements.length} accessible elements · ${result.width} × ${result.height} px` : "Reading accessibility…")}</p>
          {result?.elements.length ? <ul className="grid gap-2">
            {result.elements.map(element => <li key={element.id}>
              <details>
                <summary>{element.label || "(Unlabeled)"} · {element.role}</summary>
                <p>ID: {element.id} · Parent: {element.parent ?? "None"}</p>
                <p>Bounds: {element.rect.x}, {element.rect.y} · {element.rect.width} × {element.rect.height} px</p>
                <p>{element.enabled ? "Enabled" : "Disabled"} · {element.editable ? "Editable" : "Not editable"}</p>
              </details>
            </li>)}
          </ul> : null}
          <button type="button" className="button secondary" disabled={!result && !failure} onClick={() => setRefresh(value => value + 1)}>
            Refresh inspection
          </button>
        </section>
      </div>
    </div>
  </dialog>;
}
