import { useTranslation } from "react-i18next";
import type { Material } from "../../bindings/schema";
import { asLanguage, formatPlainDate } from "../i18n/format";
import { AlertIcon, ExternalIcon } from "./icons";

/**
 * One piece of suggested material. External material always carries the "External" label with
 * its source, jurisdiction and effective date (FR-60); the switch is exhaustive, so a new origin
 * cannot be added without deciding how it is labelled.
 */
export function MaterialItem({ item }: { item: Material }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const page = item.page === null ? null : t("material.page", { page: item.page });
  const stale = item.stale ? (
    <span className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
      <AlertIcon />
      {t("material.stale")}
    </span>
  ) : null;
  switch (item.origin) {
    case "own_record":
      return (
        <li className="flex flex-wrap items-baseline gap-x-2 text-sm">
          <span className="text-ink-2">{t("material.ownRecord")}</span>
          <span>{item.title}</span>
          {page && <span className="text-ink-2">{page}</span>}
          {item.doc_date && <span className="text-ink-2">{formatPlainDate(item.doc_date, lng)}</span>}
          {stale}
        </li>
      );
    case "external":
      return (
        <li className="flex flex-wrap items-baseline gap-x-2 text-sm">
          <span className="inline-flex items-center gap-1 self-center rounded-sm border border-ext bg-ext-wash px-1.5 font-semibold text-ext text-xs">
            <ExternalIcon />
            {t("material.external")}
          </span>
          <span>{item.title}</span>
          {page && <span className="text-ink-2">{page}</span>}
          <span className="text-ink-2">{item.source}</span>
          {item.jurisdiction && <span className="text-ink-2">{item.jurisdiction}</span>}
          {item.effective_date && (
            <span className="text-ink-2">
              {t("material.effective", { date: formatPlainDate(item.effective_date, lng) })}
            </span>
          )}
          {stale}
        </li>
      );
    default: {
      const unhandled: never = item;
      return unhandled;
    }
  }
}
