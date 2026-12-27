import { useTranslation } from "react-i18next";
import en from "./i18n/en.json";

type NamedAlert = keyof typeof en.alertName;

const isNamed = (code: string): code is NamedAlert => code in en.alertName;

/** What an alert is about, in the person's language. A code this version does not know shows as it is. */
export function useAlertName(): (code: string) => string {
  const { t } = useTranslation();
  return (code) => (isNamed(code) ? t(`alertName.${code}`) : code);
}
