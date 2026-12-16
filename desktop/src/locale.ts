export const languages = ["en", "zh-CN", "ja", "ko"] as const;
export type Language = typeof languages[number];
export type LanguagePreference = Language | "system";

export function resolveLanguage(preference: LanguagePreference, system = globalThis.navigator?.language ?? "en"): Language {
  if (preference !== "system") return preference;
  const primary = system.toLowerCase().split("-")[0];
  return primary === "zh" ? "zh-CN" : primary === "ja" || primary === "ko" ? primary : "en";
}

const commands = {
  stop: ["stop", "停止", "停止する", "中止", "중지", "멈춰"],
  continue: ["continue", "继续", "繼續", "続ける", "続行", "계속", "계속하기"],
} as const;

export function localCommand(text: string): keyof typeof commands | undefined {
  const normalized = text.trim().toLowerCase();
  return (Object.keys(commands) as (keyof typeof commands)[]).find(command =>
    (commands[command] as readonly string[]).includes(normalized));
}
