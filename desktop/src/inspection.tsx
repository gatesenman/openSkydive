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
  const [annotationStatus, setAnnotationStatus] = useState("");

  async function annotate(element: string, annotation: "circle" | "arrow") {
    try {
      await invoke("annotate_control", { target, element, annotation });
      setAnnotationStatus(annotation === "circle" ? "Circle shown." : "Arrow shown.");
    } catch (error) {
      setAnnotationStatus(String(error));
    }
  }

  async function clearAnnotation() {
    try {
      await invoke("clear_annotation");
      setAnnotationStatus("Annotation cleared.");
    } catch (error) {
      setAnnotationStatus(String(error));
    }
  }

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
                <div className="settings-actions">
                  <button type="button" className="button secondary" onClick={() => void annotate(element.id, "circle")}>Circle control</button>
                  <button type="button" className="button secondary" onClick={() => void annotate(element.id, "arrow")}>Point to control</button>
                </div>
              </details>
            </li>)}
          </ul> : null}
          <button type="button" className="button secondary" disabled={!result && !failure} onClick={() => setRefresh(value => value + 1)}>
            Refresh inspection
          </button>
          <button type="button" className="button secondary" onClick={() => void clearAnnotation()}>Clear annotation</button>
          <p role="status">{annotationStatus}</p>
        </section>
      </div>
    </div>
  </dialog>;
}
