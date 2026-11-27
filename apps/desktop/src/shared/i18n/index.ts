import i18next, { type i18n } from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./en.json";
import type { Language } from "./format";
import fr from "./fr.json";

export const locales = { en, fr } satisfies Record<Language, typeof en>;

/**
 * A fresh i18next instance with both locales bundled, so nothing is fetched. There is no
 * fallback language: a missing French key shows as a key, and a test fails on it.
 */
export function createI18n(lng: Language, onMissingKey?: (key: string) => void): i18n {
  const instance = i18next.createInstance();
  void instance.use(initReactI18next).init({
    resources: { en: { translation: en }, fr: { translation: fr } },
    lng,
    fallbackLng: false,
    initAsync: false,
    interpolation: { escapeValue: false },
    saveMissing: onMissingKey !== undefined,
    missingKeyHandler: (_lngs, _ns, key) => onMissingKey?.(key),
  });
  return instance;
}
