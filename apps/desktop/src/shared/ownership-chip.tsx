import { useTranslation } from "react-i18next";
import type { HeritageHit } from "../bindings/schema";
import type { ChipLook } from "./ui/chip";
import { AlertIcon, GoIcon, UnscoredIcon } from "./ui/icons";

const OWNERSHIP_LOOK: Record<HeritageHit["ownership"], ChipLook> = {
  ours: { icon: GoIcon, className: "border-go bg-go-wash text-go" },
  not_ours: { icon: AlertIcon, className: "border-mid bg-mid-wash text-mid" },
  unknown: { icon: UnscoredIcon, className: "border-rule-strong border-dashed text-ink-2" },
};

/** Whose document it is, by the names of the organisation. */
export function OwnershipChip({ ownership }: { ownership: HeritageHit["ownership"] }) {
  const { t } = useTranslation();
  const { icon: Icon, className } = OWNERSHIP_LOOK[ownership];
  return (
    <span
      className={`inline-flex items-center gap-1 rounded-sm border px-1.5 py-0.5 font-semibold text-xs ${className}`}
    >
      <Icon />
      {t(`workspace.ownership.${ownership}`)}
    </span>
  );
}
