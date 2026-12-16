import { invoke } from "@tauri-apps/api/core";
import { ScanLine, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "./i18n";
import type { Rect } from "./protocol";

type Inspection = {
  width: number; height: number; elements: {
    id: string; parent: string | null; role: string; label: string;
    enabled: boolean; editable: boolean; rect: Rect;
  }[];
};

export function InspectionDialog({ target, title, close }: { target: string; title: string; close: () => void }) {
  const t = useTranslation();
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
        <div className="grow"><h2 id="inspection-title">{t("Inspect selected window")}</h2><p>{title}</p></div>
        <button type="button" className="icon-button" aria-label={t("Close inspection")} onClick={close}><X size={19} /></button>
      </header>
      <div className="settings-body">
        <section className="settings-section">
          <p>{t("Read locally. Screenshots and edit values are not included.")}</p>
          <p role="status">{failure ? t(failure) : result ? t("{count} accessible elements · {width} × {height} px", { count: result.elements.length, width: result.width, height: result.height }) : t("Reading accessibility…")}</p>
          {result?.elements.length ? <ul className="grid gap-2">
            {result.elements.map(element => <li key={element.id}>
              <details>
                <summary>{element.label || t("(Unlabeled)")} · {t(element.role)}</summary>
                <p>{t("ID: {id} · Parent: {parent}", { id: element.id, parent: element.parent ?? t("None") })}</p>
                <p>{t("Bounds: {x}, {y} · {width} × {height} px", element.rect)}</p>
                <p>{element.enabled ? t("Enabled") : t("Disabled")} · {element.editable ? t("Editable") : t("Not editable")}</p>
                <div className="settings-actions">
                  <button type="button" className="button secondary" onClick={() => void annotate(element.id, "circle")}>{t("Circle control")}</button>
                  <button type="button" className="button secondary" onClick={() => void annotate(element.id, "arrow")}>{t("Point to control")}</button>
                </div>
              </details>
            </li>)}
          </ul> : null}
          <button type="button" className="button secondary" disabled={!result && !failure} onClick={() => setRefresh(value => value + 1)}>
            {t("Refresh inspection")}
          </button>
          <button type="button" className="button secondary" onClick={() => void clearAnnotation()}>{t("Clear annotation")}</button>
          <p role="status">{t(annotationStatus)}</p>
        </section>
      </div>
    </div>
  </dialog>;
}
