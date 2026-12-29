import type { Binding, Counting, ReleaseRule, Requirement, Score } from "./schema";

type Facts = Pick<Requirement, "mandatory" | "pass_fail" | "listed_as"> & { gate_ruling: { is_gate: boolean } | null };

/** Whether a requirement is a mandatory gate: open, it can lose the bid on its own (FR-41). */
export const isGate = (req: Facts): boolean => req.gate_ruling?.is_gate ?? (req.pass_fail || req.listed_as !== null);

/** As the AI read it. A gate from the list, or one that somebody set, is a matter of its own. */
export const readAs = ({ mandatory, pass_fail }: Pick<Facts, "mandatory" | "pass_fail">): Binding =>
  pass_fail ? "gate" : mandatory ? "required" : "optional";

type Counted = Facts & Pick<Requirement, "kind" | "weight"> & { counting_ruling: { counting: Counting } | null };

/** How a requirement enters the score, as the core reads it. */
export function countingOf(req: Counted): Counting {
  const importance = req.weight >= 3_000 ? "critical" : req.weight >= 2_000 ? "important" : "normal";
  return req.counting_ruling ? { ...req.counting_ruling.counting, importance } : countingAsRead(req, importance);
}

/** How it counts with this importance when nobody has said more of it. */
export const countingAsRead = (
  req: Facts & Pick<Requirement, "kind">,
  importance: Counting["importance"],
): Counting => ({
  importance,
  needs_document: isGate(req) || req.kind !== "format_rule",
  applies: true,
});

/** Whether the Authority said that it does not apply or needs no document, so that nobody else asks for it (C-10). */
export function isEasedByAuthority({
  counting_ruling: ruling,
}: {
  counting_ruling: { counting: Counting; by_authority: boolean; importance_only: boolean } | null;
}): boolean {
  if (ruling === null || !ruling.by_authority || ruling.importance_only) return false;
  return !(ruling.counting.applies && ruling.counting.needs_document);
}

/** Whether the tender binds the bidder to it. What it only asks for with "should" does not count (FR-40). */
export const binds = (req: Facts): boolean => req.mandatory || isGate(req);

/** Whether a requirement enters the score. */
export const counts = (req: Counted): boolean => binds(req) && countingOf(req).applies;

/** Whether this bid still has to answer it: no other words took its place, and it applies. */
export const isAsked = (req: Counted & { superseded: unknown }): boolean =>
  req.superseded === null && countingOf(req).applies;

/** A score in quarter points, so that sums stay whole numbers. */
export const QUARTERS = { zero: 0, quarter: 1, half: 2, full: 4 } as const satisfies Record<Score, number>;

/** The score that the rule of the bid asks for. A bid of nothing but gates has only the one over everything. */
export function decidingScore(
  rule: ReleaseRule,
  all: number | null,
  others: number | null,
): { of: ReleaseRule["kind"]; basisPoints: number | null } {
  return rule.kind === "others" && others !== null
    ? { of: "others", basisPoints: others }
    : { of: "overall", basisPoints: all };
}
