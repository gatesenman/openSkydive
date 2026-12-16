import { createContext, useContext } from "react";
import type { Language } from "./locale";
import { translate } from "./messages";

export const LanguageContext = createContext<Language>("en");

export function useTranslation() {
  const language = useContext(LanguageContext);
  return (source: string, values?: Record<string, string | number>) => translate(language, source, values);
}
