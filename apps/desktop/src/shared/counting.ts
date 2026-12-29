import { useTranslation } from "react-i18next";
import { QUARTERS } from "../bindings/gates";
import type { Counting, ScoreLine } from "../bindings/schema";

/** The points behind a score, in thousandths: a weight of 2 with half its score gives 1,000 of 2,000. */
export function pointsOf(lines: readonly Pick<ScoreLine, "weight" | "score">[]): { earned: number; possible: number } {
  let earned = 0;
  let possible = 0;
  for (const { weight, score } of lines) {
    earned += (weight * QUARTERS[score]) / QUARTERS.full;
    possible += weight;
  }
  return { earned, possible };
}

/** How a requirement counts, in a few words. */
export function useCountingText(): (counting: Counting) => string {
  const { t } = useTranslation();
  return ({ importance, needs_document, applies }) =>
    applies
      ? t(`counting.with.${needs_document ? "document" : "noDocument"}`, { importance: t(`counting.${importance}`) })
      : t("counting.notApplicable");
}
