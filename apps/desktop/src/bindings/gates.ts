import type { Binding, ReleaseRule, Requirement } from "./schema";

type Facts = Pick<Requirement, "mandatory" | "pass_fail" | "listed_as"> & { gate_ruling: { is_gate: boolean } | null };

/** Whether a requirement is a mandatory gate: open, it can lose the bid on its own (FR-41). */
export const isGate = (req: Facts): boolean => req.gate_ruling?.is_gate ?? (req.pass_fail || req.listed_as !== null);

/** As the AI read it. A gate from the list, or one that somebody set, is a matter of its own. */
export const readAs = ({ mandatory, pass_fail }: Pick<Facts, "mandatory" | "pass_fail">): Binding =>
  pass_fail ? "gate" : mandatory ? "required" : "optional";

/** Whether a requirement enters the score. What the tender only asks for with "should" does not (FR-40). */
export const counts = (req: Facts): boolean => req.mandatory || isGate(req);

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
