import { useTranslation } from "react-i18next";
import type { Band, Scored } from "../../bindings/schema";
import { Chip, type ChipLook } from "./chip";
import { AlertIcon, BlockedIcon, GoIcon, IntermediateIcon, NoGoIcon, UnscoredIcon } from "./icons";

type Verdict = Band | "good" | "blocked" | "held" | "unscored";

// One row per verdict: the word, the shape and the colour always travel together.
const LOOK: Record<Verdict, ChipLook> = {
  go: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  intermediate: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  good: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  no_go: { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  blocked: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo border-2" },
  held: { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid border-2" },
  unscored: { icon: UnscoredIcon, className: "text-ink-2 bg-sheet border-rule-strong border-dashed" },
};

/**
 * The verdict for a tender or a section, straight from the core's data. An open mandatory gate
 * outranks any band (FR-41), and nothing to score shows "Not scored", never GO. A critical requirement at zero holds a
 * bid that scores high enough. A good bid that lacks nothing but the last points says that it may not go out yet.
 */
export function VerdictChip({
  score,
  blocked,
  held = false,
  good = false,
}: {
  score: Scored;
  blocked: boolean;
  held?: boolean;
  good?: boolean;
}) {
  const { t } = useTranslation();
  const band = score?.band ?? "unscored";
  let verdict: Verdict = band;
  if (blocked) verdict = "blocked";
  else if (held && band === "go") verdict = "held";
  else if (good) verdict = "good";
  return <Chip look={LOOK[verdict]}>{t(`band.${verdict}`)}</Chip>;
}
