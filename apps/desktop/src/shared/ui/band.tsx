import { useTranslation } from "react-i18next";
import type { Band, Grade, Scored } from "../../bindings/schema";
import { Chip, type ChipLook } from "./chip";
import { AlertIcon, BlockedIcon, GoIcon, IntermediateIcon, NoGoIcon, UnscoredIcon } from "./icons";

type Verdict = Band | "blocked" | "held" | "unscored";

// One row per verdict: the word, the shape and the colour always travel together.
const LOOK: Record<Verdict, ChipLook> = {
  go: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  intermediate: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  no_go: { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  blocked: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo border-2" },
  held: { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid border-2" },
  unscored: { icon: UnscoredIcon, className: "text-ink-2 bg-sheet border-rule-strong border-dashed" },
};

/**
 * The verdict for a tender or a section, straight from the core's data. An open mandatory gate
 * outranks any band (FR-41), and nothing to score shows "Not scored", never GO. A critical requirement at zero holds a
 * bid that scores high enough. A bid that may go out also shows its grade.
 */
export function VerdictChip({
  score,
  blocked,
  held = false,
  grade = null,
}: {
  score: Scored;
  blocked: boolean;
  held?: boolean;
  grade?: Grade | null;
}) {
  const { t } = useTranslation();
  const band = score?.band ?? "unscored";
  const verdict: Verdict = blocked ? "blocked" : held && band === "go" ? "held" : band;
  const word = t(`band.${verdict}`);
  return <Chip look={LOOK[verdict]}>{grade ? t("band.withGrade", { word, grade: t(`grade.${grade}`) }) : word}</Chip>;
}
