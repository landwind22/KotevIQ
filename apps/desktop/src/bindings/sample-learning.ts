// What the sample core learned from bids before the open one. The real core counts both in `kotev-readiness`.
import type { z } from "zod";
import type { AuthorityDesk, LossReason, OperationsOverview, QualityLearning, WinningHistory } from "./schema";

type LogRow = z.input<typeof OperationsOverview>["success_log"][number];
type Desk = z.input<typeof AuthorityDesk>;
type Recurring = z.input<typeof QualityLearning>["recurring"][number];
type History = z.input<typeof WinningHistory>;

/** A bid that was decided before the app was in use, so it holds only what somebody typed. */
export interface PastRow {
  title: string;
  outcome: "won" | "lost";
  buyer: string | null;
  value: string | null;
  reason: LossReason | null;
  debrief: string;
}

export function pastRow(tenderId: string, recordedAt: number, past: PastRow): LogRow {
  return {
    tender_id: tenderId,
    title: past.title,
    outcome: past.outcome,
    score_bps: null,
    debrief: past.debrief,
    pack_loaded_at: null,
    first_draft_at: null,
    go_reached_at: null,
    approved_at: null,
    submitted_at: null,
    baseline_hours: 0,
    actual_hours: 0,
    hours_saved: 0,
    hours_delta: 0,
    recorded_at: recordedAt,
    buyer: past.buyer,
    jurisdiction: null,
    contract_value_band: past.value,
    currency: null,
    loss_reason_code: past.reason,
    addendum_count: 0,
    deadline_revision_count: 0,
    override_count: 0,
    gate_blocks_at_submit: 0,
  };
}

const DELTA = "Delta Gas Transmission Ltd";
const COASTAL = "Coastal Refining PLC";
const HARBOUR = "Harbour Power Ltd";
const past = (title: string, buyer: string, value: string, reason: LossReason | null, debrief: string): PastRow => ({
  title,
  outcome: reason === null ? "won" : "lost",
  buyer,
  value,
  reason,
  debrief,
});

export const SAMPLE_PAST: readonly PastRow[] = [
  past("Coastal gas pipeline looping, Lot 1", DELTA, "$20M-$50M", null, ""),
  past("Coastal gas pipeline looping, Lot 2", DELTA, "$20M-$50M", null, "Early site visit answered most questions."),
  past("River crossing by directional drilling", DELTA, "$5M-$20M", null, ""),
  past("Compressor station expansion", DELTA, "$50M-$100M", "price", "Second on price by 4%."),
  past("Crude oil tank farm", COASTAL, "$50M-$100M", "price", ""),
  past("Flare gas recovery", COASTAL, "$20M-$50M", "technical_score", "Method statement scored low."),
  past("Product jetty renewal", COASTAL, "$50M-$100M", "price", ""),
  past("Switchyard civil works", HARBOUR, "$5M-$20M", null, ""),
  past("Gas turbine foundations", HARBOUR, "$20M-$50M", "local_content", "Local share below the buyer’s target."),
];

/** The 95% interval of Wilson, as the core counts it. */
function shareOf(won: number, bids: number) {
  const z2 = 1.96 ** 2;
  const rate = won / bids;
  const middle = (rate + z2 / (2 * bids)) / (1 + z2 / bids);
  const reach = (1.96 * Math.sqrt((rate * (1 - rate)) / bids + z2 / (4 * bids * bids))) / (1 + z2 / bids);
  const bp = (share: number) => Math.round(Math.min(1, Math.max(0, share)) * 10_000);
  return { won, bids, rate_bp: Math.floor(rate * 10_000), low_bp: bp(middle - reach), high_bp: bp(middle + reach) };
}

export function sampleWinningHistory(log: readonly LogRow[], buyer: string | null): History {
  const decided = log.filter((row) => row.outcome === "won" || row.outcome === "lost");
  const won = (rows: readonly LogRow[]) => rows.filter((row) => row.outcome === "won").length;
  const compared = (kind: "buyer" | "value", name: string, has: (row: LogRow) => boolean | null) => {
    const [yes, no] = [true, false].map((side) => decided.filter((row) => has(row) === side)) as [LogRow[], LogRow[]];
    if (yes.length < 3 || no.length < 3) return [];
    const [own, rest] = [shareOf(won(yes), yes.length), shareOf(won(no), no.length)];
    const clear = own.low_bp > rest.high_bp || rest.low_bp > own.high_bp;
    return [{ kind, name, with: own, without: rest, clear, in_this_bid: kind === "buyer" && name === buyer }];
  };
  const is = (own: string | null, name: string) => (own === null ? null : own === name);
  const reasons = new Map<LossReason, number>();
  for (const row of decided) {
    const reason = row.loss_reason_code as LossReason | null;
    if (reason !== null) reasons.set(reason, (reasons.get(reason) ?? 0) + 1);
  }
  const enough = decided.length >= 5;
  return {
    decided: decided.length,
    won: won(decided),
    share: enough ? shareOf(won(decided), decided.length) : null,
    patterns: enough
      ? [
          ...compared("buyer", DELTA, (row) => is(row.buyer, DELTA)),
          ...compared("buyer", COASTAL, (row) => is(row.buyer, COASTAL)),
          ...compared("value", "$50M-$100M", (row) => is(row.contract_value_band, "$50M-$100M")),
        ]
      : [],
    lost_because: [...reasons].map(([reason, bids]) => ({ reason, bids })).sort((a, b) => b.bids - a.bids),
    words: null,
  };
}

const SAMPLE_RECURRING: readonly Omit<Recurring, "in_this_bid">[] = [
  { department: "finance", weakness: "expired_evidence", submissions: 4, of: 6, trend: "more_often" },
  { department: "hse", weakness: "no_evidence", submissions: 3, of: 6, trend: "less_often" },
  { department: "legal_hr_national_content", weakness: "unanswered", submissions: 3, of: 6, trend: "same" },
  { department: "core_technical", weakness: "changed_at_the_end", submissions: 2, of: 6, trend: "same" },
  { department: "qa_qc", weakness: "ai_was_wrong", submissions: 2, of: 5, trend: "less_often" },
];
const REASONS: Partial<Record<Recurring["weakness"], readonly string[]>> = {
  expired_evidence: ["met_but_evidence_expired"],
  no_evidence: ["met_without_evidence"],
  unanswered: ["not_found", "not_answered_yet"],
};

/** The weaknesses that came back, those that the open bid has now first. */
export function sampleQuality(desk: Desk): z.input<typeof QualityLearning> {
  const departmentOf = new Map(desk.sections.map((section) => [section.section_id, section.department]));
  const recurring = SAMPLE_RECURRING.map((found) => {
    const lines = desk.readiness.sections
      .filter((section) => departmentOf.get(section.section_id) === found.department)
      .flatMap((section) => section.lines);
    const reasons = REASONS[found.weakness] ?? [];
    return { ...found, in_this_bid: lines.filter((line) => reasons.includes(line.reason)).length };
  });
  return { submissions: 6, recurring: recurring.sort((a, b) => Number(b.in_this_bid > 0) - Number(a.in_this_bid > 0)) };
}
