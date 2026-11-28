import { useTranslation } from "react-i18next";
import type { PlainDate } from "../../bindings/schema";
import { asLanguage, formatPlainDate } from "../i18n/format";

/** ", expires 3 Mar 2027", or ", expired 31 Jan 2027" in No-Go red once the day has passed, as the core counts it (C-05). */
export function Expiry({ on, today }: { on: PlainDate; today: PlainDate }) {
  const { t, i18n } = useTranslation();
  const date = formatPlainDate(on, asLanguage(i18n.language));
  if (on >= today) return `, ${t("explain.expires", { date })}`;
  return (
    <>
      {", "}
      <span className="font-semibold text-nogo">{t("explain.expired", { date })}</span>
    </>
  );
}
