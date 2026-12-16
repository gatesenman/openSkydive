import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { useTranslation } from "./i18n";

export function OfflineVoice() {
  const t = useTranslation();
  const [ready, setReady] = useState<boolean>();
  const [progress, setProgress] = useState<number>();
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    void invoke<boolean>("offline_voice_status").then(
      value => { if (active) setReady(value); },
      reason => { if (active) { setReady(false); setError(String(reason)); } },
    );
    return () => { active = false; };
  }, []);

  async function download() {
    setProgress(0);
    setError("");
    try {
      await invoke("offline_voice_download", { progress: new Channel<number>(setProgress) });
      setReady(true);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setProgress(undefined);
    }
  }

  return <section className="local-model" aria-label={t("Offline voice")}>
    <strong>{t("Offline voice")}</strong>
    <p>{t("Whisper Base · 148 MB. Microphone audio stays on this device.")}</p>
    {progress !== undefined ? <div className="local-progress">
      <span role="status">{t("Downloading offline voice model…")} {progress}%</span>
      <progress aria-label={t("Download progress")} value={progress} max={100} />
      <button type="button" className="button secondary" onClick={() => {
        void invoke("offline_voice_cancel").catch(reason => setError(String(reason)));
      }}>{t("Cancel download")}</button>
    </div> : <>
      {ready === undefined && <p role="status">{t("Checking offline voice…")}</p>}
      {ready && <p role="status">{t("Offline voice is ready.")}</p>}
      <button type="button" className="button secondary" disabled={ready === undefined} onClick={() => void download()}>
        {t(ready ? "Download again" : error ? "Retry download" : "Download offline voice")}
      </button>
    </>}
    {error && <p role="alert">{t(error)}</p>}
  </section>;
}
