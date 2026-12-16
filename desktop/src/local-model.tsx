import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "./i18n";

type LocalStatus = {
  installed: boolean;
  reachable: boolean;
  automatic_install: boolean;
  managed_host: boolean;
  model: string;
  bytes: number;
  model_installed: boolean;
  hardware: { ram: number | null; vram: number | null; disk: number | null };
};
type Progress = { stage: keyof typeof stages; completed: number | null; total: number | null };
const stages = {
  installer_download: "Downloading the official Ollama installer…",
  installing: "Verifying and installing Ollama…",
  downloading: "Downloading model files…",
  verifying: "Verifying model files…",
  ready: "Local model ready.",
} as const;
const errors: Record<string, string> = {
  local_busy: "Another local setup operation is running. Wait or cancel the download, then retry.",
  local_address: "Enter a loopback Ollama address or clear the override to use the default.",
  local_not_installed: "Ollama was not found. Install it, then check again.",
  local_unreachable: "Cannot reach Ollama. Start the service or check the local address, then retry.",
  local_invalid_response: "Ollama returned an incomplete response. Update Ollama and retry.",
  local_disk: "Not enough available storage. Free up disk space and retry.",
  local_registry: "Cannot reach the model registry. Check your internet connection and retry.",
  local_pull_failed: "Ollama could not download this model. Update Ollama and retry.",
  local_cancelled: "Download cancelled. You can retry when ready.",
  local_installer_network: "Could not download the installer. Check your connection or open the official download page.",
  local_installer_signature: "The installer signature could not be verified. Nothing was run. Use the official download page.",
  local_installer_failed: "Automatic installation did not finish. Use the official download page or retry.",
  local_manual_install: "Install Ollama from ollama.com/download, then check again.",
};

export function LocalModel({ endpoint, model, onSelect }: { endpoint: string; model: string; onSelect: (model: string) => void }) {
  const t = useTranslation();
  const [status, setStatus] = useState<LocalStatus>();
  const [operation, setOperation] = useState<"local_install" | "local_start" | "local_pull">();
  const [progress, setProgress] = useState<Progress>();
  const [error, setError] = useState("");
  const [probe, setProbe] = useState(0);
  const [checking, setChecking] = useState(true);
  const scope = useRef(endpoint);
  scope.current = endpoint;
  const scopeVersion = useRef(0);
  const callback = useRef(onSelect);
  callback.current = onSelect;

  useEffect(() => {
    const version = ++scopeVersion.current;
    setStatus(undefined);
    setChecking(true);
    const timer = window.setTimeout(() => {
      void invoke<LocalStatus>("local_status", { endpoint }).then(
        value => { if (scopeVersion.current === version) { setStatus(value); setError(""); } },
        reason => { if (scopeVersion.current === version) setError(String(reason)); },
      ).finally(() => { if (scopeVersion.current === version) setChecking(false); });
    }, 250);
    return () => { window.clearTimeout(timer); scopeVersion.current++; };
  }, [endpoint, probe]);

  async function run(action: NonNullable<typeof operation>) {
    if (operation) return;
    const recommended = status?.model;
    const version = scopeVersion.current;
    setError("");
    setOperation(action);
    setProgress(undefined);
    const channel = new Channel<Progress>(event => {
      if (scopeVersion.current === version) setProgress(event);
    });
    try {
      await invoke(action, action === "local_pull" ? { endpoint, model: recommended, progress: channel }
        : action === "local_install" ? { progress: channel } : {});
      if (scopeVersion.current === version && action === "local_pull" && recommended) callback.current(recommended);
      if (scope.current === endpoint) setProbe(value => value + 1);
    } catch (reason) {
      if (scope.current === endpoint) setError(String(reason));
    } finally {
      setOperation(undefined);
      setProgress(undefined);
    }
  }

  const percent = progress && progress.total && progress.completed !== null
    ? Math.min(100, Math.floor(progress.completed * 100 / progress.total)) : undefined;
  const gib = (bytes: number) => `${(bytes / (1024 ** 3)).toFixed(1)} GiB`;
  const diskLow = status?.managed_host && status.hardware.disk !== null && status.hardware.disk < status.bytes;
  const hint = checking ? "Checking Ollama…" : status?.reachable ? "Ollama is running on this computer."
    : status?.installed ? "Ollama is installed but the service is not reachable." : "Ollama was not detected.";
  return <section className="local-model" aria-label={t("Local model setup")} aria-busy={checking}>
    <strong>{t("Local model setup")}</strong>
    <p role="status">{t(hint)}</p>
    {status && <div className="local-recommendation">
      <span>{t("Recommended vision model")}</span>
      <b>{status.model}</b><span>{t("Approx. {size} GB download.", { size: (status.bytes / 1e9).toFixed(1) })}</span>
      {status.hardware.ram !== null && <span>RAM: {gib(status.hardware.ram)}</span>}
      {status.hardware.vram !== null && <span>VRAM: {gib(status.hardware.vram)}</span>}
    </div>}
    {diskLow && !status?.model_installed && <p>{t("Free space may be too low. Free up storage before downloading.")}</p>}
    {operation && <div className="local-progress">
      <span role="status">{t(progress ? stages[progress.stage] : operation === "local_start" ? "Starting Ollama…" : operation === "local_install" ? stages.installer_download : stages.downloading)}</span>
      {operation !== "local_start" && <progress aria-label={t("Download progress")} max={100} value={percent} />}
      {percent !== undefined && <span>{operation === "local_pull" ? t("{percent}% of current file", { percent }) : `${percent}%`}</span>}
    </div>}
    {error && <p role="alert">{t(Object.hasOwn(errors, error) ? errors[error] : errors.local_pull_failed)}</p>}
    <div className="provider-actions">
      {operation === "local_pull" && <button type="button" className="button secondary" onClick={() => {
        void invoke("local_cancel").catch(reason => setError(String(reason)));
      }}>{t("Cancel download")}</button>}
      {status?.reachable && !status.model_installed && <button type="button" className="button primary" disabled={!!operation}
        onClick={() => void run("local_pull")}>{t(error ? "Retry download" : "Download model")}</button>}
      {status?.reachable && status.model_installed && <button type="button" className="button secondary" disabled={!!operation || model === status.model}
        onClick={() => onSelect(status.model)}>{t(model === status.model ? "Local model ready." : "Use recommended model")}</button>}
      {status?.managed_host && !status.reachable && status.installed && <button type="button" className="button primary" disabled={!!operation}
        onClick={() => void run("local_start")}>{t("Start Ollama")}</button>}
      {status?.managed_host && !status.reachable && !status.installed && status.automatic_install && error !== "local_installer_signature" &&
        <button type="button" className="button primary" disabled={!!operation} onClick={() => void run("local_install")}>{t("Install Ollama")}</button>}
      {!status?.reachable && !checking && <button type="button" className="button secondary" disabled={!!operation}
        onClick={() => { void invoke("open_ollama_download").catch(reason => setError(String(reason))); }}>{t("Official download page")}</button>}
      {(!status?.reachable || error) && <button type="button" className="button secondary" disabled={checking || !!operation}
        onClick={() => setProbe(value => value + 1)}>{t("Check again")}</button>}
    </div>
  </section>;
}
