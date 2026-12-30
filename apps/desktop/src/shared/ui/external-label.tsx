import { useTranslation } from "react-i18next";
import { ExternalIcon } from "./icons";

/** Marks text that is not from the organisation's own record (FR-60). */
export function ExternalLabel() {
  const { t } = useTranslation();
  return (
    <span className="inline-flex items-center gap-1 rounded-sm border border-ext bg-ext-wash px-1.5 py-0.5 font-semibold text-ext text-xs">
      <ExternalIcon />
      {t("material.external")}
    </span>
  );
}
