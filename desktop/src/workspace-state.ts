import type { Mode, Proposal, Status, Update } from "./protocol";
import type { LanguagePreference } from "./locale";

export type Theme = "dark" | "light";
export type TargetWindow = { id: string; title: string };
export type Provider = typeof providers[number][0];
export type Settings = {
  provider: Provider; endpoint: string; model: string; share_image: boolean; show_image: boolean;
  spoken_reply: "auto" | "off" | "local" | "provider";
  language: LanguagePreference;
};
export const defaults: Settings = {
  provider: "open_router", endpoint: "", model: "google/gemini-3.1-flash-lite", share_image: false, show_image: true, spoken_reply: "auto", language: "system",
};
export const providers = [
  ["open_router", "OpenRouter", "google/gemini-3.1-flash-lite", "https://openrouter.ai/keys"],
  ["open_ai", "OpenAI", "gpt-4.1-mini", "https://platform.openai.com/api-keys"],
  ["anthropic", "Anthropic", "claude-haiku-4-5", "https://console.anthropic.com/settings/keys"],
  ["gemini", "Gemini", "gemini-2.5-flash", "https://aistudio.google.com/apikey"],
  ["ollama", "Local (Ollama)", "qwen2.5vl:7b", ""],
  ["codex", "ChatGPT plan (Codex CLI)", "default", ""],
  ["demo", "Offline demo", "", ""],
  ["qwen", "Qwen (DashScope)", "qwen-plus", "https://modelstudio.console.alibabacloud.com/"],
  ["deep_seek", "DeepSeek", "deepseek-chat", "https://platform.deepseek.com/api_keys"],
  ["moonshot", "Moonshot (Kimi)", "kimi-k2.5", "https://platform.moonshot.cn/console/api-keys"],
  ["zhipu", "Zhipu GLM", "glm-4.7-flash", "https://open.bigmodel.cn/usercenter/apikeys"],
  ["silicon_flow", "SiliconFlow", "Qwen/Qwen2.5-7B-Instruct", "https://cloud.siliconflow.cn/account/ak"],
  ["open_ai_responses", "OpenAI Responses", "gpt-4.1-mini", "https://platform.openai.com/api-keys"],
  ["gemini_computer_use", "Gemini Computer Use", "gemini-2.5-computer-use-preview-10-2025", "https://aistudio.google.com/apikey"],
  ["open_ai_realtime", "OpenAI Realtime", "gpt-realtime", "https://platform.openai.com/api-keys"],
  ["gemini_live", "Gemini Live", "gemini-2.5-flash-native-audio-preview-12-2025", "https://aistudio.google.com/apikey"],
  ["qwen_omni", "Qwen Omni (experimental)", "qwen-omni-turbo-realtime", "https://modelstudio.console.alibabacloud.com/"],
  ["custom", "Custom (OpenAI-compatible)", "", ""],
] as const;
export const preset = (provider: Provider) => providers.find(([id]) => id === provider)!;
export const usesCompatibleSpeech = (provider: Provider) => provider === "open_ai" || provider === "custom";
export const usesOfflineSpeech = (provider: Provider, voiceKey: "checking" | "ready" | "missing", localEndpoint: boolean) =>
  provider === "ollama" || !(isLive(provider) || usesCompatibleSpeech(provider)) || voiceKey === "missing" && !localEndpoint;
export function selectProvider(settings: Settings, provider: Provider): Settings {
  return { ...defaults, show_image: settings.show_image, language: settings.language, provider, model: preset(provider)[2] };
}
export function filterModels(models: string[], search: string) {
  return models.filter(model => model.toLowerCase().includes(search.trim().toLowerCase()));
}
export const isLive = (provider: Provider) => provider === "open_ai_realtime" || provider === "gemini_live" || provider === "qwen_omni";
export const modes: [Mode, string][] = [["guide", "Guide"], ["dry-run", "Dry-run"], ["background", "Background"], ["drive", "Drive"]];
export const statusMessage: Record<Status, string> = {
  preview: "Preview only. No input was sent.",
  verified: "Verified in a fresh observation of the selected window.",
  applied: "Action sent and the window observed again.",
  unverified: "The action was attempted, but its result could not be verified.",
  denied: "Approval declined. No input was sent for this step.",
  stopped: "Stopped. Any completed action is not undone.",
  done: "Task complete.",
  step_limit: "Step limit reached. Review the result in the selected window.",
};

export type PanelUpdate = Update & {
  element_label: string | null;
  thumbnail: string | null;
  receipt: { status: Status; thumbnail: string | null } | null;
  warning: string | null;
  approval_deadline_ms: number | null;
};
export type StepCard = {
  proposal: Proposal;
  element: string | null;
  number: number;
  status: Status | "pending" | "running" | "error";
  thumbnail?: string | null;
  approvalDeadline?: number;
};
export type Turn = {
  id: string;
  request: string;
  target: string;
  mode: Mode;
  steps: StepCard[];
  result?: { status: Status | "error"; text: string };
};

export type AuditEntry = {
  id: string; time: number; verb: string; window: string; element: string | null;
  status: "applied" | "verified" | "unverified" | "denied";
};
const auditKey = "openSkydive.audit.v1";
const auditLimit = 100;

export function auditEntry(proposal: Proposal, status: Status, time = Date.now()): AuditEntry | undefined {
  if (status !== "applied" && status !== "verified" && status !== "unverified" && status !== "denied") return;
  return {
    id: proposal.id, time, verb: proposal.action.kind, window: proposal.window,
    element: "element" in proposal.action ? proposal.action.element : null, status,
  };
}

export function loadAudit(storage: Pick<Storage, "getItem"> = localStorage): AuditEntry[] {
  try {
    const entries: unknown = JSON.parse(storage.getItem(auditKey) ?? "[]");
    if (!Array.isArray(entries)) return [];
    return entries.slice(0, auditLimit).flatMap((entry: AuditEntry | null) => {
      if (!entry || typeof entry.id !== "string" || typeof entry.window !== "string" ||
        typeof entry.verb !== "string" || typeof entry.time !== "number" ||
        !Number.isFinite(new Date(entry.time).getTime()) ||
        (entry.element !== null && typeof entry.element !== "string") ||
        !["applied", "verified", "unverified", "denied"].includes(entry.status)) return [];
      const { id, time, verb, window, element, status } = entry;
      return [{ id, time, verb, window, element, status }];
    });
  } catch { return []; }
}

export function saveAudit(entries: AuditEntry[], storage: Pick<Storage, "setItem"> = localStorage) {
  try { storage.setItem(auditKey, JSON.stringify(entries.slice(0, auditLimit))); }
  catch { /* History remains available until the window closes. */ }
}

const settingsKey = "openSkydive.settings";
const settingsVersion = 2;
const onboardingKey = "openSkydive.onboarding";

export const onboardingSteps = ["Permissions", "Provider", "Data disclosure", "Local test"] as const;

export function needsOnboarding(storage: Pick<Storage, "getItem"> = localStorage) {
  try { return storage.getItem(onboardingKey) !== "1"; }
  catch { return false; }
}

export function finishOnboarding(storage: Pick<Storage, "setItem"> = localStorage) {
  try { storage.setItem(onboardingKey, "1"); }
  catch { /* Setup remains available from Settings. */ }
}

function storedObject(raw: string | null): Record<string, unknown> {
  try {
    const parsed = JSON.parse(raw ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

export function decodeSettings(raw: string | null): Settings {
  const stored = storedObject(raw);
  const fields = stored.version === settingsVersion || stored.version === 1 ? stored.settings : stored.version === undefined ? stored : null;
  if (!fields || typeof fields !== "object" || Array.isArray(fields)) return { ...defaults };
  const candidate = fields as Partial<Settings> & { baseUrl?: unknown };
  const endpoint = typeof candidate.endpoint === "string" ? candidate.endpoint : typeof candidate.baseUrl === "string" ? candidate.baseUrl : "";
  let provider = providers.find(([id]) => id === candidate.provider)?.[0] ?? defaults.provider;
  if (stored.version !== settingsVersion && provider === "open_ai" && endpoint.trim()) {
    provider = endpoint.trim().replace(/\/+$/, "") === "https://api.openai.com/v1" ? "open_ai" : "custom";
  }
  return {
    provider,
    endpoint,
    model: typeof candidate.model === "string" && candidate.model.trim() ? candidate.model : preset(provider)[2],
    share_image: candidate.share_image === true,
    show_image: typeof candidate.show_image === "boolean" ? candidate.show_image : defaults.show_image,
    spoken_reply: candidate.spoken_reply === "off" || candidate.spoken_reply === "local" || candidate.spoken_reply === "provider"
      ? candidate.spoken_reply : defaults.spoken_reply,
    language: candidate.language === "en" || candidate.language === "zh-CN" || candidate.language === "ja" || candidate.language === "ko" ? candidate.language : "system",
  };
}

export function loadSettings(): Settings {
  try {
    return decodeSettings(localStorage.getItem(settingsKey));
  } catch {
    return { ...defaults };
  }
}

export function saveSettings(settings: Settings, storage: Pick<Storage, "getItem" | "setItem"> = localStorage) {
  const { version } = storedObject(storage.getItem(settingsKey));
  if (version !== undefined && version !== 1 && version !== settingsVersion) return;
  storage.setItem(settingsKey, JSON.stringify({ version: settingsVersion, settings }));
}

export function modelLabel(settings: Settings) {
  return settings.provider === "demo"
    ? "Offline demo"
    : settings.model.trim() || providers.find(([value]) => value === settings.provider)?.[1] || "Model";
}

export function finishTurn(turn: Turn, status: Status | "error", text: string): Turn {
  return {
    ...turn,
    steps: turn.steps.map(step => step.status === "pending" || step.status === "running" ? { ...step, status } : step),
    result: { status, text },
  };
}

export function runsAutomatically(proposal: Proposal | null | undefined): boolean {
  return proposal?.mode === "drive" && !proposal.needs_approval && proposal.action.kind !== "highlight";
}

export function receiveUpdate(turn: Turn, update: PanelUpdate): Turn {
  const { proposal, receipt } = update;
  const steps = turn.steps.map(step => (step.status === "pending" || step.status === "running") && receipt
    ? { ...step, status: receipt.status, thumbnail: receipt.thumbnail ?? step.thumbnail }
    : step);
  if (proposal) {
    steps.push({
      proposal, number: update.step + 1, status: proposal.needs_approval ? "pending" : runsAutomatically(proposal) ? "running" : "preview",
      element: update.element_label, thumbnail: update.thumbnail,
      approvalDeadline: update.approval_deadline_ms === null ? undefined
        : performance.now() + Math.max(0, update.approval_deadline_ms - Date.now()),
    });
    return { ...turn, steps, result: undefined };
  }
  const result = update.warning
    ? { status: "error" as const, text: `Could not continue: ${update.warning}` }
    : { status: update.status, text: update.note ?? statusMessage[update.status] };
  return finishTurn({ ...turn, steps }, result.status, result.text);
}
