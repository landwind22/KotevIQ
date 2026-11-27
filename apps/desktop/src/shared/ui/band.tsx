import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { Band, Scored } from "../../bindings/schema";
import { BlockedIcon, GoIcon, IntermediateIcon, NoGoIcon, UnscoredIcon } from "./icons";

type Verdict = Band | "blocked" | "unscored";

// One row per verdict: the word, the shape and the colour always travel together.
const LOOK: Record<Verdict, { icon: () => ReactNode; className: string }> = {
  go: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  intermediate: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  no_go: { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  blocked: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo border-2" },
  unscored: { icon: UnscoredIcon, className: "text-ink-2 bg-sheet border-rule-strong border-dashed" },
};

/**
 * The verdict for a tender or a section, straight from the core's data. An open mandatory gate
 * outranks any band (FR-41), and nothing to score shows "Not scored", never GO.
 */
export function VerdictChip({ score, blocked }: { score: Scored; blocked: boolean }) {
  const { t } = useTranslation();
  const verdict: Verdict = blocked ? "blocked" : (score?.band ?? "unscored");
  const { icon: Icon, className } = LOOK[verdict];
  return (
    <span
      className={`inline-flex min-h-6 items-center gap-1.5 whitespace-nowrap rounded-sm border px-2 font-semibold text-xs tracking-wide ${className}`}
    >
      <Icon />
      {t(`band.${verdict}`)}
    </span>
  );
}
