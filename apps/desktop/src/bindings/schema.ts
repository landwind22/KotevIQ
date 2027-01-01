// Stand-in for the bindings tauri-specta generates from the Rust commands. The generated file
// replaces this module; until then these schemas mirror the serde output of
// crates/kotev-domain (readiness.rs, tender.rs, org.rs, suggestion.rs, time.rs) field for field.
// Every object is strict, so a field the interface does not know, a path included, is refused.
import { z } from "zod";

const uuid7 = z.uuid({ version: "v7" });
// A name made from content: 64 lower-case hex characters of SHA-256. A tender's ID is its
// Work Pack's, the name of its creation event; a section version is named by its sealed file.
const hashName = z.string().regex(/^[0-9a-f]{64}$/);
export const TenderId = hashName.brand<"TenderId">();
export const SectionId = uuid7.brand<"SectionId">();
export const ReqId = uuid7.brand<"ReqId">();
const KeyId = uuid7.brand<"KeyId">();
export const DocId = uuid7.brand<"DocId">();
const OrgId = uuid7.brand<"OrgId">();
export const VersionId = hashName.brand<"VersionId">();
const MissingItemId = uuid7.brand<"MissingItemId">();
const EvidenceId = uuid7.brand<"EvidenceId">();
const DeviceId = uuid7.brand<"DeviceId">();
export const SuggestionId = uuid7.brand<"SuggestionId">();
const ApprovalId = uuid7.brand<"ApprovalId">();
const MilestoneId = uuid7.brand<"MilestoneId">();
const AlertId = uuid7.brand<"AlertId">();
const DoubtId = uuid7.brand<"DoubtId">();
const AttemptId = uuid7.brand<"AttemptId">();
const HitId = uuid7.brand<"HitId">();
const OfferId = uuid7.brand<"OfferId">();

export const UtcMillis = z.int().brand<"UtcMillis">();

function isNamedZone(name: string): boolean {
  // Mirrors TzName::parse: a fixed offset such as "+01:00" ignores daylight saving.
  if (!(name.includes("/") || name === "UTC")) return false;
  try {
    new Intl.DateTimeFormat("en", { timeZone: name });
    return true;
  } catch {
    return false;
  }
}
export const TzName = z.string().refine(isNamedZone, "not a named IANA time zone").brand<"TzName">();
export const PlainDate = z.iso.date().brand<"PlainDate">();
const NonEmptyText = z.string().trim().min(1);
export const Sha256Hex = z.string().regex(/^[0-9a-f]{64}$/);
export const PageNo = z.int().min(1);
const Weight = z.int().min(1);
// A display string the core chose to show. A slash or backslash would make it a path.
const DisplayName = NonEmptyText.refine((s) => !/[/\\]/.test(s), "a display name is never a path");

export const Band = z.enum(["no_go", "intermediate", "go"]);
const Score = z.enum(["zero", "quarter", "half", "full"]);
export type Score = z.infer<typeof Score>;
const ScoreReason = z.enum([
  "met_with_evidence",
  "met_by_authority_reason",
  "met_without_need_of_evidence",
  "met_but_evidence_expired",
  "met_without_evidence",
  "partly_met",
  "partly_met_but_evidence_expired",
  "partly_met_without_evidence",
  "not_met",
  "not_found",
  "not_answered_yet",
]);
export const Role = z.enum(["authority", "bid_manager", "department_lead"]);
export const Department = z.enum(["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"]);
const TenderStatus = z.enum(["draft", "open", "with_authority", "approved", "submitted", "closed", "shredded"]);
const SectionStatus = z.enum(["not_started", "drafting", "published", "with_authority", "reviewed"]);
const RequirementKind = z.enum(["requirement", "returnable_document", "format_rule"]);
export const RequirementStatus = z.enum([
  "extracted",
  "assigned",
  "in_progress",
  "met",
  "partly_met",
  "not_met",
  "not_found",
]);
const Confidence = z.enum(["low", "medium", "high"]);
export const EvidenceForm = z.enum(["extract", "whole_file"]);
const Outcome = z.enum(["won", "lost", "withdrawn", "no_bid", "no_decision"]);
const KeyStatus = z.enum(["issued", "active", "suspended", "revoked"]);

export const Deadline = z.strictObject({ at: UtcMillis, tz: TzName });

const ConfirmedDeadline = z.strictObject({
  deadline: Deadline,
  submission_method: NonEmptyText,
  confirmed_by: KeyId,
  confirmed_at: UtcMillis,
});

export const LossReason = z.enum([
  "price",
  "technical_score",
  "not_conforming",
  "track_record",
  "local_content",
  "delivery_time",
  "capacity",
  "buyer_stopped",
  "other",
]);

const Weakness = z.enum([
  "unanswered",
  "not_met",
  "partly_met",
  "no_evidence",
  "expired_evidence",
  "met_by_reason",
  "changed_at_the_end",
  "ai_was_wrong",
]);

/** What a department's answers were weak in, in `submissions` of its latest `of` releases (FR-108). */
const Recurring = z.strictObject({
  department: Department,
  weakness: Weakness,
  submissions: z.int().min(2),
  of: z.int().min(2),
  trend: z.enum(["more_often", "less_often", "same", "unknown"]),
  /** How many requirements of the open bid have it now. */
  in_this_bid: z.int().min(0),
});

const Tender = z.strictObject({
  tender_id: TenderId,
  org_id: OrgId,
  title: NonEmptyText,
  buyer: z.string().nullable(),
  reference_no: z.string().nullable(),
  jurisdiction: z.string().nullable(),
  status: TenderStatus,
  critical: z.boolean(),
  confirmed: ConfirmedDeadline.nullable(),
  outcome: Outcome.nullable(),
  /** Why there was no win, when the Authority said so (FR-109). */
  lost_because: LossReason.nullable(),
  submitted_at: UtcMillis.nullable(),
  closed_at: UtcMillis.nullable(),
  retention_until: UtcMillis.nullable(),
  shredded_at: UtcMillis.nullable(),
  key_epoch: z.int().min(1),
  created_at: UtcMillis,
});

const SectionVersion = z.strictObject({
  version_id: VersionId,
  seq: z.int().min(1),
  author_key_id: KeyId,
  parent_version_id: VersionId.nullable(),
  created_at: UtcMillis,
});

const Section = z.strictObject({
  section_id: SectionId,
  department: Department,
  owner_key_id: KeyId,
  status: SectionStatus,
  versions: z.array(SectionVersion),
});

const EvidenceRef = z.strictObject({
  evidence_id: EvidenceId,
  form: EvidenceForm,
  content_hash: Sha256Hex,
  doc_date: PlainDate.nullable(),
  expires_on: PlainDate.nullable(),
});

// serde's external tagging: {"replaced_by": "<id>"}, "withdrawn" by an addendum, or "struck" by the Authority.
const Supersession = z.union([z.strictObject({ replaced_by: ReqId }), z.enum(["withdrawn", "struck"])]);

const GateRuling = z.strictObject({
  is_gate: z.boolean(),
  reason: NonEmptyText,
  ruled_by: KeyId,
  ruled_at: UtcMillis,
});

/** How one requirement enters the score (FR-40, ADR-0082). */
const Counting = z.strictObject({
  importance: z.enum(["normal", "important", "critical"]),
  needs_document: z.boolean(),
  /** One that does not apply to this bid leaves the score and the gates. */
  applies: z.boolean(),
});
export type Counting = z.infer<typeof Counting>;

const CountingRuling = z.strictObject({
  counting: Counting,
  reason: NonEmptyText,
  ruled_by: KeyId,
  by_authority: z.boolean(),
  /** The clause got new words, or turned into a mandatory gate, after this was said. */
  importance_only: z.boolean(),
  ruled_at: UtcMillis,
});

const Requirement = z.strictObject({
  req_id: ReqId,
  doc_id: DocId,
  section_id: SectionId,
  shared_with: z.array(SectionId),
  clause_ref: z.string().nullable(),
  page: PageNo,
  quote: NonEmptyText,
  kind: RequirementKind,
  /** The tender words it as an obligation. */
  mandatory: z.boolean(),
  /** The tender says that failing it disqualifies the bid. */
  pass_fail: z.boolean(),
  /** The words that a correction replaced, the oldest first. A component on the list may be named in them only. */
  read_before: z.array(NonEmptyText),
  /** The component on the Authority's list that the clause names. */
  listed_as: NonEmptyText.nullable(),
  /** Stands above the two facts before it. */
  gate_ruling: GateRuling.nullable(),
  /** One of the Bid Manager does not take a gate out of the count. */
  counting_ruling: CountingRuling.nullable(),
  condition: z.string().nullable(),
  weight: Weight,
  confidence: Confidence.nullable(),
  status: RequirementStatus,
  override_reason: NonEmptyText.nullable(),
  evidence: z.array(EvidenceRef),
  superseded: Supersession.nullable(),
  extracted_at: UtcMillis,
});

/** How binding a requirement is, as the Authority read it. The bid loses without a gate, and only a gate or a required one counts. */
const Binding = z.enum(["gate", "required", "optional"]);
export type Binding = z.infer<typeof Binding>;

/** Something that the Bid Manager or the Authority called wrong in the AI's work (FR-107). */
const Doubt = z.strictObject({
  doubt_id: DoubtId,
  req_id: ReqId,
  /** The requirement as it was read, or the text of the last release that was accepted at this moment. */
  about: z.union([z.literal("reading"), z.strictObject({ inserted_text: z.strictObject({ accepted_at: UtcMillis }) })]),
  kind: z.enum(["not_in_source", "wrong_words", "wrong_meaning", "weak_source"]),
  note: NonEmptyText,
  raised_by: KeyId,
  raised_at: UtcMillis,
  settled: z
    .strictObject({
      outcome: z.discriminatedUnion("kind", [
        z.strictObject({ kind: z.enum(["stands", "struck"]) }),
        z.strictObject({ kind: z.literal("corrected"), req_id: ReqId, quote: NonEmptyText, binding: Binding }),
      ]),
      reason: NonEmptyText,
      settled_by: KeyId,
      settled_at: UtcMillis,
    })
    .nullable(),
});
export type Doubt = z.infer<typeof Doubt>;
export type DoubtId = Doubt["doubt_id"];

const ReadabilityReport = z.strictObject({
  pages_scanned: z.int().min(0),
  pages_unreadable: z.int().min(0),
  password_protected: z.boolean(),
  ocr_confidence: z.int().min(0).max(100).nullable(),
});

const documentBase = {
  doc_id: DocId,
  file_name: DisplayName,
  sha256: Sha256Hex,
  pages: z.int().min(0).nullable(),
  readability: ReadabilityReport,
  received_at: UtcMillis,
};
// DocKind is flattened into the document with its "kind" tag.
const TenderDocument = z.discriminatedUnion("kind", [
  z.strictObject({ ...documentBase, kind: z.literal("main") }),
  z.strictObject({ ...documentBase, kind: z.literal("annex") }),
  z.strictObject({ ...documentBase, kind: z.literal("addendum"), addendum_no: z.int().min(1) }),
]);

const missingBase = {
  item_id: MissingItemId,
  req_id: ReqId,
  brief: NonEmptyText,
  required_format: z.string().nullable(),
  standard_ref: z.string().nullable(),
  source_hint: z.string().nullable(),
  owner_key_id: KeyId,
};
// MissingItemStatus is flattened into the item with its "status" tag.
export const MissingItem = z.discriminatedUnion("status", [
  z.strictObject({ ...missingBase, status: z.literal("open") }),
  z.strictObject({ ...missingBase, status: z.literal("requested") }),
  z.strictObject({ ...missingBase, status: z.literal("resolved"), resolved_at: UtcMillis, evidence: EvidenceRef }),
  z.strictObject({ ...missingBase, status: z.literal("waived"), reason: NonEmptyText, waived_by: KeyId }),
]);

const KeyHolder = z.strictObject({
  key_id: KeyId,
  person: NonEmptyText,
  role: Role,
  department: Department.nullable(),
  status: KeyStatus,
  device_id: DeviceId.nullable(),
  activated_at: UtcMillis.nullable(),
  revoked_at: UtcMillis.nullable(),
});

const ScoreLine = z.strictObject({
  req_id: ReqId,
  weight: Weight,
  score: Score,
  reason: ScoreReason,
  is_gate: z.boolean(),
  needs_document: z.boolean(),
  blocks_gate: z.boolean(),
});

/** The weight of a critical requirement. At zero it holds the bid, as an open gate does. */
export const CRITICAL_WEIGHT = 3_000;
export const isOpenCritical = (line: Pick<z.infer<typeof ScoreLine>, "is_gate" | "score" | "weight">): boolean =>
  !line.is_gate && line.score === "zero" && line.weight >= CRITICAL_WEIGHT;

/** How many requirements stand where. `with_document` and `document_missing` count those that need one. */
const ItemCounts = z.strictObject({
  answered: z.int().min(0),
  partly_answered: z.int().min(0),
  unanswered: z.int().min(0),
  with_document: z.int().min(0),
  document_missing: z.int().min(0),
  not_applicable: z.int().min(0),
});
export type ItemCounts = z.infer<typeof ItemCounts>;

/** NO-GO ends here, in basis points. */
export const INTERMEDIATE_BP = 6_000;
/** From here a bid is a good one. It may still not go out before it reaches the least score of its rule. */
export const GOOD_BP = 8_000;

/**
 * When a bid may be released, next to every mandatory gate being closed: `overall` is one score over everything that
 * counts, `others` the score of everything but the gates.
 */
const ReleaseRule = z.strictObject({
  kind: z.enum(["overall", "others"]),
  at_least_bp: z.int().min(7_000).max(10_000),
});
export type ReleaseRule = z.infer<typeof ReleaseRule>;

// The core sends Tally::basis_points() (rounded down) next to the band, because the raw
// u64 tally can exceed what a JavaScript number holds exactly. The interface never scores.
const BasisPoints = z.int().min(0).max(10_000);

const SectionReadinessWire = z.strictObject({
  section_id: SectionId,
  basis_points: BasisPoints.nullable(),
  others_basis_points: BasisPoints.nullable(),
  band: Band.nullable(),
  gate_open: z.int().min(0),
  counts: ItemCounts,
  lines: z.array(ScoreLine),
});

const TenderReadinessWire = z.strictObject({
  basis_points: BasisPoints.nullable(),
  others_basis_points: BasisPoints.nullable(),
  band: Band.nullable(),
  blocked: z.boolean(),
  open_doubts: z.int().min(0),
  open_critical: z.int().min(0),
  ready: z.boolean(),
  /** A good bid that may not be released yet: it lacks nothing but the last points of its score. */
  good: z.boolean(),
  /** The score is within two points of the least one, so a single judgement can decide. */
  close_call: z.boolean(),
  counts: ItemCounts,
  sections: z.array(SectionReadinessWire),
  computed_at: UtcMillis,
  rule: ReleaseRule,
});

type BandName = z.infer<typeof Band>;
/** A score the core computed. `null` means nothing to score, which is never GO. */
export type Scored = { basis_points: number; band: BandName } | null;

/** A section with nothing but gates has no other score to reach. */
export function bandFor(all: number, others: number | null, rule: ReleaseRule): BandName {
  if ((rule.kind === "overall" ? all : (others ?? 10_000)) >= rule.at_least_bp) return "go";
  return (rule.kind === "overall" ? all : (others ?? all)) >= INTERMEDIATE_BP ? "intermediate" : "no_go";
}

// Refuses a reply whose band disagrees with its own score and rule. Exact, because
// floor(earned * 10000 / possible) >= bp holds exactly when earned * 10000 >= bp * possible.
function scored(
  raw: { basis_points: number | null; others_basis_points: number | null; band: BandName | null },
  rule: ReleaseRule,
): Scored | "inconsistent" {
  if (raw.basis_points === null || raw.band === null) {
    return raw.basis_points === raw.band ? null : "inconsistent";
  }
  return bandFor(raw.basis_points, raw.others_basis_points, rule) === raw.band
    ? { basis_points: raw.basis_points, band: raw.band }
    : "inconsistent";
}

function checkedSection(s: z.infer<typeof SectionReadinessWire>, rule: ReleaseRule) {
  const score = scored(s, rule);
  if (score === "inconsistent") return { refusal: "section band disagrees with its score" };
  if (s.gate_open !== s.lines.filter((l) => l.blocks_gate).length) return { refusal: "open gates disagree with lines" };
  const { section_id, others_basis_points, gate_open, counts, lines } = s;
  return { section: { section_id, score, others_basis_points, gate_open, counts, lines } };
}

function refuse(ctx: z.RefinementCtx, input: unknown, message: string): never {
  ctx.issues.push({ code: "custom", message, input });
  return z.NEVER;
}

interface Holds {
  blocked: boolean;
  open_doubts: number;
  open_critical: number;
}
const nothingButTheScoreHolds = (holds: Holds): boolean =>
  !holds.blocked && holds.open_doubts === 0 && holds.open_critical === 0;

/** Whether a bid may be released, and whether one that may not is a good one all the same. */
export function standingOf(
  holds: Holds,
  scores: { all: number | null; others: number | null; band: BandName | null },
  rule: ReleaseRule,
): { ready: boolean; good: boolean } {
  const { all, others, band } = scores;
  const isOnlyAboutTheScore = nothingButTheScoreHolds(holds);
  const deciding = (rule.kind === "overall" ? all : (others ?? all)) ?? 0;
  return {
    ready: isOnlyAboutTheScore && band === "go",
    good: isOnlyAboutTheScore && band === "intermediate" && deciding >= GOOD_BP,
  };
}

const TenderReadiness = TenderReadinessWire.transform((raw, ctx) => {
  const overall = scored(raw, raw.rule);
  if (overall === "inconsistent") return refuse(ctx, raw, "overall band disagrees with its score");
  const sections = [];
  for (const s of raw.sections) {
    const checked = checkedSection(s, raw.rule);
    if ("refusal" in checked) return refuse(ctx, raw, checked.refusal);
    sections.push(checked.section);
  }
  if (raw.blocked !== raw.sections.some((s) => s.gate_open > 0)) {
    return refuse(ctx, raw, "blocked disagrees with open gates");
  }
  if (raw.open_critical !== raw.sections.flatMap((s) => s.lines).filter(isOpenCritical).length) {
    return refuse(ctx, raw, "open critical requirements disagree with lines");
  }
  const { ready, good } = standingOf(
    raw,
    { all: raw.basis_points, others: raw.others_basis_points, band: raw.band },
    raw.rule,
  );
  if (raw.ready !== ready) {
    return refuse(ctx, raw, "ready disagrees with the gates, the doubts, the critical requirements and the band");
  }
  if (raw.good !== good) return refuse(ctx, raw, "good disagrees with what holds the bid and the score");
  const { basis_points: _all, band: _band, sections: _wire, ...kept } = raw;
  return { ...kept, score: overall, sections };
});

// Material offered for a requirement. External material (the Reference Library) carries its
// source, jurisdiction and effective date (FR-60), so it can always be labelled.
const materialBase = { req_id: ReqId, title: DisplayName, page: PageNo.nullable(), stale: z.boolean() };
const Material = z.discriminatedUnion("origin", [
  z.strictObject({ ...materialBase, origin: z.literal("own_record"), doc_date: PlainDate.nullable() }),
  z.strictObject({
    ...materialBase,
    origin: z.literal("external"),
    source: NonEmptyText,
    jurisdiction: z.string().nullable(),
    effective_date: PlainDate.nullable(),
  }),
]);

export const Session = z.strictObject({
  key_id: KeyId,
  person: NonEmptyText,
  role: Role,
  department: Department.nullable(),
  /** The user's own zone, read from the operating system by the core. */
  time_zone: TzName,
  current_tender_id: TenderId.nullable(),
});

const ReviewDecision = z.enum(["accepted", "rejected", "corrected"]);
const SuggestionOrigin = z.enum(["own_record", "external"]);

/** A text that the Authority put in a released bid, as the lead of its section reads it. */
const OwnInsertion = z.strictObject({
  clause_ref: z.string().nullable(),
  quote: NonEmptyText,
  text: NonEmptyText,
  origin: SuggestionOrigin,
  reason: NonEmptyText.nullable(),
  /** What the lead had given when the Authority decided. */
  decided_with: z.discriminatedUnion("kind", [
    z.strictObject({ kind: z.literal("draft"), seq: z.int().min(1) }),
    z.strictObject({ kind: z.enum(["no_draft", "other_section", "not_noted"]) }),
  ]),
});
export type OwnInsertion = z.infer<typeof OwnInsertion>;

const releaseBase = { round: z.int().min(1), released_at: UtcMillis };
/** The latest release and what the owner of each section says about it. */
const ReleaseReviews = z.strictObject({
  ...releaseBase,
  sections: z.array(
    z.strictObject({
      section_id: SectionId,
      department: Department,
      review: ReviewDecision.nullable(),
      new_draft: z.boolean(),
    }),
  ),
});
/** The latest release as one owner sees it, without the answers of the others (C-11). */
const OwnRelease = z.strictObject({
  ...releaseBase,
  approval_id: ApprovalId,
  change_count: z.int().min(0),
  /** The texts that the Authority put in this section, and why. Null when the release says only how many the bid holds. */
  insertions: z.array(OwnInsertion).nullable(),
  /** Those that the release before it held and this one does not. */
  left_out: z.array(OwnInsertion),
  review: ReviewDecision.nullable(),
});

const Components = z.array(NonEmptyText);

/** What the bid cannot do without, as the Authority entered it, and every change of its rules. */
const BidRules = z.strictObject({
  components: Components,
  /** The components that no clause of the tender names. */
  not_in_tender: z.array(NonEmptyText),
  /** The oldest first. */
  changes: z.array(
    z.strictObject({
      rules: z.strictObject({ release: ReleaseRule, components: Components }),
      changed_by: KeyId,
      changed_at: UtcMillis,
    }),
  ),
  /** What the Authority set last, on their own PC, while this bid has no rules of its own. The form starts with them. */
  from_last_bid: z.strictObject({ release: ReleaseRule, components: Components }).nullable(),
});

export const AuthorityDesk = z.strictObject({
  tender: Tender,
  readiness: TenderReadiness,
  rules: BidRules,
  sections: z.array(Section),
  requirements: z.array(Requirement),
  missing_items: z.array(MissingItem),
  key_holders: z.array(KeyHolder),
  /** The settled ones included. */
  doubts: z.array(Doubt),
  release: ReleaseReviews.nullable(),
});

export const SectionWorkspace = z
  .strictObject({
    tender: Tender,
    section: Section,
    /** Every section this key owns in the tender, the open one included. */
    my_sections: z.array(z.strictObject({ section_id: SectionId, department: Department })),
    readiness: SectionReadinessWire,
    rule: ReleaseRule,
    requirements: z.array(Requirement),
    documents: z.array(TenderDocument),
    material: z.array(Material),
    /** The items of this section's own requirements, the closed ones included. */
    missing_items: z.array(MissingItem),
    /** The open doubts about this section's own requirements. */
    doubts: z.array(Doubt),
    /** What this department's answers were weak in before, more than once. */
    recurring: z.array(Recurring),
    release: OwnRelease.nullable(),
  })
  .transform((raw, ctx) => {
    const checked = checkedSection(raw.readiness, raw.rule);
    if ("refusal" in checked) return refuse(ctx, raw, checked.refusal);
    if (checked.section.section_id !== raw.section.section_id) {
      return refuse(ctx, raw, "readiness is for another section");
    }
    return { ...raw, readiness: checked.section };
  });

export type TenderId = z.infer<typeof TenderId>;
export type SectionId = z.infer<typeof SectionId>;
export type ApprovalId = z.infer<typeof ApprovalId>;
export type KeyId = z.infer<typeof KeyId>;
export type PageNo = z.infer<typeof PageNo>;
export type DocId = z.infer<typeof DocId>;
export type TzName = z.infer<typeof TzName>;
export type PlainDate = z.infer<typeof PlainDate>;
export type UtcMillis = z.infer<typeof UtcMillis>;
export type Band = BandName;
export type Role = z.infer<typeof Role>;
export type Session = z.infer<typeof Session>;
export type SyncStatus = z.infer<typeof SyncStatus>;
export type Deadline = z.infer<typeof Deadline>;
export type Requirement = z.infer<typeof Requirement>;
export type MissingItem = z.infer<typeof MissingItem>;
export type MissingItemId = z.infer<typeof MissingItemId>;
export type MilestoneId = z.infer<typeof MilestoneId>;
export type TenderStatus = z.infer<typeof Tender>["status"];
export type KeyHolder = z.infer<typeof KeyHolder>;
export type Material = z.infer<typeof Material>;
export type SectionReadiness = z.infer<typeof TenderReadiness>["sections"][number];
export type ScoreLine = SectionReadiness["lines"][number];
export type AuthorityDesk = z.infer<typeof AuthorityDesk>;
export type SectionWorkspace = z.infer<typeof SectionWorkspace>;

export const ErrorCode = z.enum([
  "not_enrolled",
  "not_allowed",
  "not_found",
  "shredded",
  "refused",
  "unavailable",
  "corrupt",
  "denied",
  "conflict",
  "invalid",
  "code_mistyped",
  "code_mismatch",
  "not_listed",
  "already_pinned",
  "directory_refused",
  "not_synced_before_the_loss",
  "take_over_unsealable",
  "key_not_committed",
  "creation_does_not_open",
  "recovery_pull_failed",
  "no_vendor_key",
  "licence_unreadable",
  "licence_not_genuine",
  "licence_for_another_pc",
  "licence_expired",
  "update_not_genuine",
  "file_not_opened",
  "file_type_not_read",
  "already_added",
  "held_back",
  "clock_off",
]);
export const CommandError = z.strictObject({ code: ErrorCode, message: z.string() });

const SyncEnd = z.enum(["finished", "stopped", "out_of_reach"]);

const Pass = z.strictObject({
  at: UtcMillis,
  sync_end: SyncEnd,
  n_17: z.boolean(),
  /** N-17 for another reason than a place that is out of reach. */
  left_out: z.boolean(),
  n_19: z.boolean(),
  succession_unchecked: z.int().nonnegative(),
  /** Why the sync did not finish. */
  failure: CommandError.nullable(),
  /** Why the check of the reminders and of the due deletions did not finish. */
  reminders_failure: CommandError.nullable(),
  n_17_objects: z.array(z.string()),
  from_a_newer_app: z.int().nonnegative(),
});

export const SyncStatus = z.strictObject({
  last_synced_at: UtcMillis.nullable(),
  online: z.boolean(),
  last_pass: Pass.nullable(),
  /** The changes of this PC that have not reached the Work Pack. */
  unsent: z.int().min(0),
});

const Base64Of32Bytes = z.string().regex(/^[A-Za-z0-9+/]{43}=$/);
const DevicePublic = z.strictObject({
  device_id: DeviceId,
  ed25519_public: Base64Of32Bytes,
  x25519_public: Base64Of32Bytes,
});

function isDevicePublicJson(text: string): boolean {
  try {
    return DevicePublic.safeParse(JSON.parse(text)).success;
  } catch {
    return false;
  }
}

const CROCKFORD_BASE32 = "[0-9A-HJKMNP-TV-Z]";
export const FingerprintCode = z
  .string()
  .regex(new RegExp(`^${CROCKFORD_BASE32}{5}(-${CROCKFORD_BASE32}{5}){5}-${CROCKFORD_BASE32}{2}$`));

/** A code as the key holder typed it, without the spaces and dashes the core ignores. */
export const CodeSymbols = z
  .string()
  .transform((typed) => typed.replace(/[\s-]/g, ""))
  .pipe(z.string().regex(/^[0-9A-Za-z]{32}$/))
  .brand<"CodeSymbols">();

export const ThisPc = z.strictObject({
  public_keys: z.string().refine(isDevicePublicJson, "not a PC's public keys"),
  fingerprint_code: FingerprintCode,
});

const PageKind = z.enum(["native", "scan", "garbled_text", "image"]);
const CriticalFieldKind = z.enum([
  "part_or_standard_code",
  "monetary_or_percentage",
  "quantity_or_unit",
  "date_or_deadline",
]);
const CriticalField = z.strictObject({
  kind: CriticalFieldKind,
  value: NonEmptyText,
  lookalike: z.boolean(),
});
export const NormalizedBbox = z
  .tuple([
    z.int().min(0).max(10_000),
    z.int().min(0).max(10_000),
    z.int().min(0).max(10_000),
    z.int().min(0).max(10_000),
  ])
  .refine(([x0, y0, x1, y1]) => x0 < x1 && y0 < y1, "bbox must be non-degenerate");
export const SourceCrop = z.strictObject({
  doc_id: DocId,
  page: PageNo,
  bbox: NormalizedBbox,
  width: z.int().min(1).max(1_600),
  height: z.int().min(1).max(2_400),
  sha256: Sha256Hex,
  png_base64: z.string().min(1).max(2_800_000),
});

const SourceClause = z.strictObject({
  req_id: ReqId,
  clause_ref: z.string().nullable(),
  quote: NonEmptyText,
  counts: z.boolean(),
  is_gate: z.boolean(),
  status: RequirementStatus,
  review_reasons: z.array(z.string()),
  critical_fields: z.array(CriticalField),
  crop_bbox: NormalizedBbox.nullable(),
});

export const SourcePage = z.strictObject({
  doc_id: DocId,
  file_name: DisplayName,
  kind: z.enum(["main", "annex", "addendum"]),
  sha256: Sha256Hex,
  page: PageNo,
  total_pages: z.int().min(1).nullable(),
  readability: ReadabilityReport,
  clauses: z.array(SourceClause),
  /** The words of the page itself. Null on a PC that did not read the file, and for a lead (C-11). */
  page_text: z.string().nullable(),
  page_kind: PageKind.nullable(),
  page_ocr_used: z.boolean(),
  page_ocr_confidence: z.int().min(0).max(100).nullable(),
  can_render_crop: z.boolean(),
});

const MilestoneView = z.strictObject({
  milestone_id: MilestoneId,
  label: NonEmptyText,
  due_at: UtcMillis,
  department: Department.nullable(),
});

const ReadinessPointLabel = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("snapshot"), number: z.int().min(1) }),
  z.strictObject({ kind: z.literal("latest_pass") }),
]);

const ReadinessPoint = z.strictObject({
  at: UtcMillis,
  basis_points: BasisPoints,
  gate_open: z.int().min(0),
  label: ReadinessPointLabel,
  /** Why the score moved since the point before. The parts add up to the whole move. */
  change: z.strictObject({ scope_bp: z.int(), expired_bp: z.int(), work_bp: z.int() }).nullable(),
  /** None for a point from before the app counted them. */
  counts: ItemCounts.nullable(),
  /** Which formula made the score. Points of two formulas cannot be compared. */
  model: z.int().min(1),
});

const DeadlineChangeView = z.strictObject({
  from_at: UtcMillis,
  from_tz: TzName,
  to_at: UtcMillis,
  to_tz: TzName,
  reason: NonEmptyText.nullable(),
  changed_at: UtcMillis,
});

const ForecastRisk = z.enum(["on_track", "at_risk", "insufficient_data"]);

const ReadinessForecast = z.strictObject({
  snapshots_used: z.int().min(0),
  velocity_bp_per_day: z.int().nullable(),
  projected_bp_at_deadline: BasisPoints.nullable(),
  estimated_days_to_go: z.int().min(0).nullable(),
  risk: ForecastRisk,
});

const AdvisoryDimensionCode = z.enum([
  "gate_compliance",
  "readiness_score",
  "schedule_margin",
  "evidence_freshness",
  "historical_win_rate",
]);

const AdvisoryDimensionStatus = z.enum(["strong", "caution", "critical", "insufficient_data"]);

const BidAdvisoryDimension = z.strictObject({
  code: AdvisoryDimensionCode,
  status: AdvisoryDimensionStatus,
  value_bp: BasisPoints.nullable(),
  detail_count: z.int(),
});

const BidRecommendation = z.enum(["go_bid", "conditional_bid", "no_bid_watch", "insufficient_evidence"]);

const CounterfactualLift = z.strictObject({
  req_id: ReqId,
  blocks_gate: z.boolean(),
  score_impact_bp: BasisPoints,
});

const BidAdvisory = z.strictObject({
  recommendation: BidRecommendation,
  open_gate_count: z.int().min(0),
  current_bp: BasisPoints.nullable(),
  days_to_deadline: z.int().nullable(),
  expiring_evidence_count: z.int().min(0),
  historical_sample_size: z.int().min(0),
  historical_win_rate_bp: BasisPoints.nullable(),
  historical_win_ci_low_bp: BasisPoints.nullable(),
  historical_win_ci_high_bp: BasisPoints.nullable(),
  dimensions: z.array(BidAdvisoryDimension),
  counterfactuals: z.array(CounterfactualLift),
});

const ExpiringEvidenceAlert = z.strictObject({
  req_id: ReqId,
  section_id: SectionId,
  evidence_id: EvidenceId,
  expires_on: PlainDate,
  days_remaining: z.int(),
  blocks_gate: z.boolean(),
  expires_before_deadline: z.boolean(),
});

export const ReadinessDetail = z.strictObject({
  documents: z.array(TenderDocument),
  milestones: z.array(MilestoneView),
  trend: z.array(ReadinessPoint),
  deadline_changes: z.array(DeadlineChangeView),
  forecast: ReadinessForecast,
  bid_advisory: BidAdvisory,
  expiring_evidence: z.array(ExpiringEvidenceAlert),
});

const SuggestionState = z.enum([
  "proposed",
  "passed_checks",
  "failed_checks",
  "accepted",
  "rejected",
  "released",
  "clause_replaced",
  "found_wrong",
  "source_not_ours",
  "source_held_back",
  "offer_held_back",
  "names_other_client",
  "source_gone",
]);

/** What became of an accepted text or its sources since the decision. */
const LostProof = z.enum([
  "source_not_ours",
  "source_held_back",
  "offer_held_back",
  "names_other_client",
  "source_gone",
]);

const SuggestionChecks = z.strictObject({
  freshness: z.boolean(),
  confidentiality: z.boolean(),
  consistency: z.boolean(),
  coverage: z.boolean(),
});

/** Whose document a file is. Nobody can tell before the Authority enters the organisation's names. */
const Ownership = z.enum(["ours", "not_ours", "unknown"]);

const SuggestionSource = z.strictObject({
  source_ref: DisplayName,
  title: DisplayName,
  doc_id: DocId.nullable(),
  page: PageNo.nullable(),
  doc_date: PlainDate.nullable(),
  stale: z.boolean(),
  /** Null for a text that is no file of this PC. */
  ownership: Ownership.nullable(),
  /** The text the suggestion was checked against. Null for one that was saved before this was kept. */
  passage: NonEmptyText.nullable(),
  /** The Bid Manager who offered it. Null for a file of the Authority's own PC. */
  offered_by: NonEmptyText.nullable(),
});

const ExternalMeta = z.strictObject({
  source: NonEmptyText,
  jurisdiction: z.string().nullable(),
  effective_date: PlainDate.nullable(),
});

const SuggestionDecided = z.strictObject({
  accepted: z.boolean(),
  by_person: NonEmptyText,
  at: UtcMillis,
  reason: NonEmptyText.nullable(),
});

const LeadPassage = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("closest"), text: NonEmptyText }),
  z.strictObject({ kind: z.enum(["none_close", "file", "not_on_this_pc"]) }),
]);

/** What the lead of a section had published about one requirement, the newest draft first. */
const LeadInput = z.strictObject({
  owner: NonEmptyText,
  drafts: z.array(
    z.strictObject({
      seq: z.int().min(1),
      by_person: NonEmptyText,
      published_at: UtcMillis,
      status: RequirementStatus.nullable(),
      passage: LeadPassage,
    }),
  ),
});
export type LeadInput = z.infer<typeof LeadInput>;

const TracedWhat = z.discriminatedUnion("kind", [
  z.strictObject({
    kind: z.literal("text_decided"),
    /** `left_out`: a release does not hold the text, and the one before it did. */
    decision: z.enum(["accepted", "rejected", "taken_back", "left_out"]),
    text: NonEmptyText,
    origin: SuggestionOrigin,
    /** Null on every PC but the Authority's, which keeps its sources to itself (C-19). */
    sources: z
      .array(
        z.strictObject({
          /** Null once somebody erased the index that this PC made of its files. */
          title: DisplayName.nullable(),
          page: PageNo.nullable(),
          doc_date: PlainDate.nullable(),
          passage: NonEmptyText.nullable(),
          /** The Bid Manager who offered it. Null for a file of the Authority's own PC. */
          offered_by: NonEmptyText.nullable(),
        }),
      )
      .nullable(),
    /** The last release that holds the text, or for `left_out` the first that does not. */
    released_in: z.int().min(1).nullable(),
  }),
  z.strictObject({ kind: z.literal("status_set"), from: RequirementStatus, to: RequirementStatus }),
  /** `was_requested`: the lead had asked for the document by then. */
  z.strictObject({ kind: z.literal("item_waived"), brief: NonEmptyText, was_requested: z.boolean() }),
  z.strictObject({ kind: z.literal("gate_set"), was_gate: z.boolean(), is_gate: z.boolean() }),
  z.strictObject({ kind: z.literal("counting_set"), from: Counting, to: Counting }),
  z.strictObject({ kind: z.literal("moved"), to: Department, dropped: RequirementStatus }),
  z.strictObject({ kind: z.literal("reading_corrected"), to: NonEmptyText, was: Binding, binding: Binding }),
  z.strictObject({ kind: z.literal("reading_struck") }),
]);

/** Every change that somebody made by hand after the leads wrote, the newest first. */
export const ChangeTrace = z.strictObject({
  tender_title: NonEmptyText,
  changes: z.array(
    z.strictObject({
      req_id: ReqId,
      clause_ref: z.string().nullable(),
      page: PageNo,
      quote: NonEmptyText,
      department: Department,
      what: TracedWhat,
      by_person: NonEmptyText,
      at: UtcMillis,
      reason: NonEmptyText.nullable(),
      lead: LeadInput,
    }),
  ),
});
export type ChangeTrace = z.infer<typeof ChangeTrace>;

const SuggestionView = z
  .strictObject({
    suggestion_id: SuggestionId,
    req_id: ReqId,
    clause_ref: z.string().nullable(),
    doc_id: DocId,
    page: PageNo,
    department: Department,
    round: z.int().min(1),
    anchor: NonEmptyText,
    original_excerpt: NonEmptyText,
    text: NonEmptyText,
    origin: SuggestionOrigin,
    external_meta: ExternalMeta.nullable(),
    sources: z.array(SuggestionSource),
    checks: SuggestionChecks.nullable(),
    state: SuggestionState,
    decided: SuggestionDecided.nullable(),
    /** Null for a text that is not accepted. The bid is not released with one that is held back or names a client. */
    lost_proof: LostProof.nullable(),
    refusal_reason: NonEmptyText.nullable(),
    lead: LeadInput,
  })
  .superRefine((item, ctx) => {
    if (item.origin === "external" && item.external_meta === null) {
      ctx.addIssue({ code: "custom", message: "external suggestion must carry external metadata" });
    }
    if (item.state === "accepted" || item.state === "released") {
      const checksPassed =
        item.checks?.freshness && item.checks.confidentiality && item.checks.consistency && item.checks.coverage;
      if (item.sources.length === 0 || !checksPassed) {
        ctx.addIssue({ code: "custom", message: "accepted suggestion violates C-09" });
      }
    }
  });

const AutomationHygiene = z.strictObject({
  rapid_accept_count: z.int().min(0),
  max_rapid_accept_streak: z.int().min(0),
  median_review_ms: z.int().min(0).nullable(),
  override_count: z.int().min(0),
  live_requirement_count: z.int().min(0),
  override_ratio_bp: BasisPoints,
  rapid_accept_warning: z.boolean(),
  high_override_warning: z.boolean(),
});

const BidPack = z.strictObject({
  file_name: NonEmptyText,
  size_bytes: z.int().min(1),
  section_files: z.int().min(0),
  released_at: UtcMillis,
});
export const BidPackSaved = z.strictObject({ file_name: NonEmptyText });

export const FinalPolish = z
  .strictObject({
    tender_id: TenderId,
    tender_title: NonEmptyText,
    tender_status: TenderStatus,
    round: z.int().min(1),
    blocked: z.boolean(),
    open_gates: z.int().min(0),
    open_doubts: z.int().min(0),
    open_critical: z.int().min(0),
    overall_basis_points: BasisPoints.nullable(),
    others_basis_points: BasisPoints.nullable(),
    overall_band: Band.nullable(),
    /** Whether the bid may be released. */
    ready: z.boolean(),
    good: z.boolean(),
    rule: ReleaseRule,
    /** The components on the list of the bid that no clause of the tender names. */
    not_in_tender: z.array(NonEmptyText),
    suggestions: z.array(SuggestionView),
    automation_hygiene: AutomationHygiene,
    bid_pack: BidPack.nullable(),
    /** Whether the local model runs now, so the Authority can ask for a suggestion. */
    local_ai: z.boolean(),
    /** The sections whose latest draft is a file that the consistency check cannot read. */
    unread_drafts: z.array(Department),
    /** Whether anyone entered the organisation's names, so that its own files can be told from others. */
    organisation_named: z.boolean(),
  })
  .superRefine((view, ctx) => {
    if (view.blocked !== view.open_gates > 0) {
      ctx.addIssue({ code: "custom", message: "blocked must match whether open_gates > 0" });
    }
    if ((view.overall_basis_points === null) !== (view.overall_band === null)) {
      ctx.addIssue({ code: "custom", message: "overall_basis_points and overall_band must both be present or null" });
    }
    const { ready, good } = standingOf(
      view,
      { all: view.overall_basis_points, others: view.others_basis_points, band: view.overall_band },
      view.rule,
    );
    if (view.ready !== ready) {
      ctx.addIssue({
        code: "custom",
        message: "ready must match the gates, the doubts, the critical ones and the band",
      });
    }
    if (view.good !== good) {
      ctx.addIssue({ code: "custom", message: "good must match what holds the bid and the score" });
    }
  });

const DraftFinding = z.discriminatedUnion("kind", [
  z.strictObject({
    kind: z.enum([
      "not_in_source",
      "conflicts_with_draft",
      "names_other_client",
      "old_price",
      "old_headcount",
      "old_certificate",
      "old_project_value",
      "source_ended",
    ]),
    words: NonEmptyText,
  }),
  z.strictObject({ kind: z.enum(["personal_data", "no_source"]), words: z.null() }),
]);

export const DraftOutcome = z.discriminatedUnion("result", [
  z.strictObject({ result: z.literal("suggested"), suggestion_id: SuggestionId }),
  z.strictObject({
    result: z.literal("gap"),
    reason: z.enum([
      "no_matching_files",
      "only_files_of_others",
      "only_held_files",
      "only_held_offers",
      "no_answer_in_files",
      "unusable_reply",
      "failed_checks",
    ]),
    findings: z.array(DraftFinding),
  }),
]);

/** What came of asking the local model for a suggestion, and Final Polish as it is now. */
export const SuggestionDraft = z.strictObject({
  polish: FinalPolish,
  outcome: DraftOutcome,
  /** The files that fit and were not used, because they do not name the organisation. */
  left_out: z.array(NonEmptyText),
  /** The own files that fit and wait until somebody allows them. */
  held_back: z.array(NonEmptyText),
  /** The files of the offered passages that wait until the Bid Manager allows them. */
  held_offers: z.array(NonEmptyText),
});

const AlertCode = z.enum(["N-01", "N-03", "N-04", "N-17", "N-19"]);
const AlertChannel = z.enum(["in_app", "os", "ics", "email", "push", "sms"]);
const AlertScheduleStatus = z.enum(["scheduled", "sent", "delivered", "failed", "deferred_quiet", "cancelled"]);
const DeliveryOutcome = z.enum(["sent", "delivered", "failed", "escalated_desk"]);

const ScheduledAlertSubject = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("deadline") }),
  z.strictObject({ kind: z.literal("milestone"), name: NonEmptyText.nullable() }),
  z.strictObject({ kind: z.literal("clock_skew"), offset_minutes: z.int() }),
  z.strictObject({ kind: z.literal("sync_contested"), unchecked: z.int().min(0) }),
]);

const ScheduledAlert = z.strictObject({
  alert_id: AlertId,
  code: AlertCode,
  subject: ScheduledAlertSubject,
  scheduled_at: UtcMillis,
  channel: AlertChannel,
  recipient_person: NonEmptyText,
  recipient_role: Role,
  recipient_tz: TzName,
  status: AlertScheduleStatus,
  quiet_deferred_to: UtcMillis.nullable(),
  attempt_count: z.int().min(0),
  standby_escalated: z.boolean(),
  error_code: NonEmptyText.nullable(),
});

const DeliveryAttempt = z.strictObject({
  attempt_id: AttemptId,
  attempted_at: UtcMillis,
  code: AlertCode,
  channel: AlertChannel,
  recipient_person: NonEmptyText,
  outcome: DeliveryOutcome,
  error_code: NonEmptyText.nullable(),
  standby_used: z.boolean(),
});

const SyncIntegrity = z.strictObject({
  /** `null` before the first pass of the window. */
  sync_end: SyncEnd.nullable(),
  n_17: z.boolean(),
  left_out: z.boolean(),
  n_19: z.boolean(),
  clock_offset_minutes: z.int().nullable(),
  succession_unchecked: z.int().min(0),
  workpack_store_mode: z.enum(["hosted_api", "shared_folder"]),
  last_pass_failure: ErrorCode.nullable(),
  n_17_objects: z.array(z.string()),
  from_a_newer_app: z.int().nonnegative(),
});

export const AlertsDelivery = z.strictObject({
  tender_id: TenderId,
  tender_title: NonEmptyText,
  critical: z.boolean(),
  deadline: Deadline.nullable(),
  quiet_hours_start: NonEmptyText,
  quiet_hours_end: NonEmptyText,
  keeps_log: z.boolean(),
  schedule: z.array(ScheduledAlert),
  deliveries: z.array(DeliveryAttempt),
  sync_integrity: SyncIntegrity,
});

const DepartmentUseful = z.strictObject({
  department: Department,
  useful_known: z.int().min(0),
  useful_forgotten: z.int().min(0),
  not_useful: z.int().min(0),
  total_rated: z.int().min(0),
});

const DeptRoiRollup = z.strictObject({
  quarter: NonEmptyText,
  department: Department,
  tender_count: z.int().min(0),
  useful_known: z.int().min(0),
  useful_forgotten: z.int().min(0),
  not_useful: z.int().min(0),
});

const BenchmarkRun = z.strictObject({
  fixture_id: NonEmptyText,
  dataset_kind: z.enum(["synthetic", "pilot"]),
  mode: NonEmptyText,
  requirements_scored: z.int().min(0),
  confident_wrong_met: z.int().min(0),
  decoy_passed: z.int().min(0),
  decoy_total: z.int().min(0),
  median_tok_s_hundredths: z.int().min(0).nullable(),
  peak_rss_mib: z.int().min(0).nullable(),
  brier_bp: BasisPoints.nullable(),
  ece_bp: BasisPoints.nullable(),
  macro_f1_bp: BasisPoints.nullable(),
  measured_on: PlainDate,
});

const ModelRoleCode = z.enum(["generation_8gb", "generation_16gb", "generation_32gb", "embedding"]);

const ModelStatus = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("pinned_observed"), median_tok_s_hundredths: z.int().min(0) }),
  z.strictObject({ kind: z.literal("pinned_embedding") }),
  z.strictObject({ kind: z.literal("pinned_reference_cpu"), median_tok_s_hundredths: z.int().min(0) }),
  z.strictObject({ kind: z.literal("pinned_unmeasured") }),
  z.strictObject({ kind: z.literal("unpinned") }),
]);

const ModelInventory = z.strictObject({
  name: DisplayName,
  role: ModelRoleCode,
  licence: NonEmptyText,
  pin_state: z.enum(["pinned", "unpinned"]),
  sha256_prefix: NonEmptyText.nullable(),
  size_mb: z.int().min(0).nullable(),
  status: ModelStatus,
});

const AiModelTelemetry = z.strictObject({
  model_name: NonEmptyText,
  operation_name: NonEmptyText,
  invocations: z.int().min(0),
  errors: z.int().min(0),
  p50_duration_ms: z.int().min(0),
  p95_duration_ms: z.int().min(0),
  median_tok_s_hundredths: z.int().min(0).nullable(),
  peak_rss_mib: z.int().min(0).nullable(),
  total_input_tokens: z.int().min(0),
  total_output_tokens: z.int().min(0),
});

const ChannelDeliveryMetric = z.strictObject({
  route: NonEmptyText,
  attempts: z.int().min(0),
  delivered: z.int().min(0),
  late: z.int().min(0),
  failed: z.int().min(0),
});

const ReminderSla = z.strictObject({
  total_attempts: z.int().min(0),
  delivered_on_time: z.int().min(0),
  late_deliveries: z.int().min(0),
  failed_attempts: z.int().min(0),
  on_time_bp: BasisPoints.nullable(),
  channels: z.array(ChannelDeliveryMetric),
});

const PolishRoi = z.strictObject({
  proposed: z.int().min(0),
  accepted: z.int().min(0),
  rejected: z.int().min(0),
  accept_rate_bp: BasisPoints.nullable(),
  stale_source_count: z.int().min(0),
  freshness_failures: z.int().min(0),
  confidentiality_failures: z.int().min(0),
  consistency_failures: z.int().min(0),
  coverage_failures: z.int().min(0),
});

const JobQueueSummary = z.strictObject({
  queued: z.int().min(0),
  running: z.int().min(0),
  done: z.int().min(0),
  failed: z.int().min(0),
});

const ProviderSendCount = z.strictObject({
  provider: NonEmptyText,
  sends: z.int().min(0),
});

const OperationalAnalytics = z.strictObject({
  reminder_sla: ReminderSla,
  polish_roi: PolishRoi,
  automation_hygiene: AutomationHygiene,
  jobs: JobQueueSummary,
  external_sends: z.array(ProviderSendCount),
  deadline_change_count: z.int().min(0),
  addendum_count: z.int().min(0),
});

const Evaluator = z.union([z.literal(1), z.literal(2)]);

/** Whether the released bid can be scored, and how far its blind test got. */
const BlindTest = z.strictObject({
  state: z.enum(["not_released", "unchanged", "ready"]),
  agreed_gap_bp: BasisPoints.nullable(),
  scored: z.array(Evaluator),
  /** Whether a sheet of this tender can come back, also from a round before this one. */
  has_packs: z.boolean(),
});

const BlindScore = z.strictObject({
  tender_id: TenderId,
  title: NonEmptyText,
  round: z.int().min(1),
  evaluator: Evaluator,
  original_bp: BasisPoints,
  polished_bp: BasisPoints,
  rail_bp: BasisPoints,
  agreed_gap_bp: BasisPoints,
  is_within_gap: z.boolean(),
  no_answer_found: z.int().min(0),
});

/** What the app made of a score sheet that came back. */
export const BlindSheet = z.discriminatedUnion("outcome", [
  z.strictObject({ outcome: z.literal("recorded"), evaluator: Evaluator }),
  z.strictObject({ outcome: z.literal("not_ours") }),
  z.strictObject({ outcome: z.literal("unfinished"), rows: z.array(z.int().min(1)).min(1) }),
]);

export const PilotMetrics = z.strictObject({
  dataset_kind: z.enum(["synthetic", "pilot"]),
  useful_forgotten: z.array(DepartmentUseful),
  dept_roi_rollups: z.array(DeptRoiRollup),
  suppressed_roi_cohorts: z.int().min(0),
  blind_test: BlindTest,
  blind_scores: z.array(BlindScore),
  benchmark_runs: z.array(BenchmarkRun),
  models: z.array(ModelInventory),
  ai_telemetry: z.array(AiModelTelemetry),
  operational_analytics: OperationalAnalytics,
});

const PrivacyFlag = z.enum(["identity_document", "director_personal_details", "confidential", "past_client_material"]);

/** Every warning that a person on this PC allowed for a file. */
export const Reuse = z.strictObject({
  content_hash: Sha256Hex,
  allowed: z.strictObject({ flags: z.array(PrivacyFlag), clients: z.array(z.string()) }),
});

export const MatchRatingAck = z.strictObject({
  content_hash: Sha256Hex,
  department: Department,
  useful: z.boolean(),
  forgotten: z.boolean(),
});

export const SignedAnalyticsBundle = z.strictObject({
  format: z.enum(["json", "csv"]),
  generated_at: UtcMillis,
  device_id: DeviceId,
  payload_sha256: Sha256Hex,
  signature_hex: NonEmptyText,
  payload: z.string(),
});

/** One passage of the organisation's own documents. The Reference Library comes in a list of its own. */
const HeritageHit = z.strictObject({
  hit_id: HitId,
  title: DisplayName,
  excerpt: NonEmptyText,
  ownership: Ownership,
  doc_date: PlainDate.nullable(),
  expires_on: PlainDate.nullable(),
  /** Why what it states may hold no more. */
  age: z.array(z.enum(["expired", "partly_expired", "old_certificate", "old_price", "superseded_policy"])),
  /** What its file holds that not everybody may read. */
  flags: z.array(PrivacyFlag),
  /** The other clients that the passage names. */
  other_clients: z.array(z.string()),
  /** Whether a flag of the file was not allowed, so that it cannot be evidence. */
  is_file_held: z.boolean(),
  /** Nothing of it is used again until a person on this PC allows what it warns of. */
  is_held: z.boolean(),
  page: PageNo.nullable(),
  rrf_score_bp: BasisPoints,
  lexical_rank: z.int().min(1).nullable(),
  semantic_rank: z.int().min(1).nullable(),
  content_hash: Sha256Hex,
  /** Names the passage when the Bid Manager offers it to the Authority. */
  passage_hash: Sha256Hex,
  ocr_used: z.boolean(),
  ocr_confidence: z.int().min(0).max(100).nullable(),
  rated_useful: z.boolean().nullable(),
  rated_forgotten: z.boolean().nullable(),
});

/** One public source of the Reference Library, as the vendor recorded it. */
const LibrarySource = z.strictObject({
  name: NonEmptyText,
  licence: NonEmptyText,
  /** What may be passed on, and on which terms. */
  redistribution: NonEmptyText,
  /** Null for an international standard. */
  jurisdiction: NonEmptyText.nullable(),
  effective_date: PlainDate.nullable(),
});
const LibraryPassage = z.strictObject({ source: LibrarySource, excerpt: NonEmptyText });

export const HeritageSearch = z.strictObject({
  engine: NonEmptyText,
  query: z.string(),
  hits: z.array(HeritageHit),
  /** Public text that holds the same words. Nothing is attached, offered or drafted from it. */
  library: z.array(LibraryPassage),
});

const OfferedPassage = z.strictObject({
  offer_id: OfferId,
  /** The requirement as it is worded now. */
  req_id: ReqId,
  clause_ref: z.string().nullable(),
  clause_page: PageNo,
  quote: NonEmptyText,
  /** False once the requirement left the bid. */
  stands: z.boolean(),
  title: DisplayName,
  passage: NonEmptyText,
  page: PageNo.nullable(),
  doc_date: PlainDate.nullable(),
  ownership: Ownership,
  /** Whether a draft may rest on it: once the organisation has a name, the document has to hold it. */
  may_prove: z.boolean(),
  note: NonEmptyText.nullable(),
  by_person: NonEmptyText,
  offered_at: UtcMillis,
  /**
   * Why no draft may rest on it: this PC holds its document back, or it names a client that the Bid Manager was not told
   * of. Null while one may.
   */
  withheld: z.enum(["held_here", "names_client"]).nullable(),
});

export const OfferedPassages = z.strictObject({
  /** Why nobody can offer a passage now. Null while the Bid Manager can. */
  closed: z.enum(["released", "closed"]).nullable(),
  /** The last change on this PC is not in the Work Pack yet. */
  unsent: z.boolean(),
  offers: z.array(OfferedPassage),
});

export const TenderOutcome = z.enum(["won", "lost", "withdrawn", "no_bid"]);
export const LockAction = z.enum(["status", "lock", "unlock", "configure"]);

export const DiskEncryptionStatus = z.strictObject({
  encrypted: z.boolean(),
  method: NonEmptyText,
  enforced: z.boolean(),
});

export const AppLockStatus = z.strictObject({
  configured: z.boolean(),
  locked: z.boolean(),
  timeout_minutes: z.int().min(1),
});

export const NotificationSettings = z.strictObject({
  email: z.string().nullable(),
  push_endpoint: z.string().nullable(),
  sms_number: z.string().nullable(),
  time_zone: NonEmptyText,
  bid_manager: z.boolean(),
});

export const Recovered = z.strictObject({
  epochs: z.array(z.int().min(1)),
  refused_count: z.int().min(0),
});

/** A kit that is made and not yet in force. The core shows it once. */
export const RecoveryKit = z.strictObject({
  /** Stands on each of its sheets, and tells them from the sheets of another kit. */
  code: NonEmptyText,
  shares: z.array(NonEmptyText).length(3),
});

/** The kit in force, and whether every tender on this PC opens with it. */
export const KitInForce = z.strictObject({
  code: NonEmptyText,
  every_tender: z.boolean(),
});

/** Where this PC keeps Work Packs. It carries the folder's name, never its path (C-19). */
export const WorkPackPlace = z.strictObject({
  kind: z.enum(["private_folder", "shared_folder", "hosted_api"]),
  folder_name: z.string().nullable(),
  reachable: z.boolean(),
});

export const TakeOverProposal = z.strictObject({
  keep_code: NonEmptyText,
  removed: z.array(NonEmptyText),
  review: z.array(NonEmptyText),
});

export const CeremonyAck = z.strictObject({
  event_id: hashName,
});

const DirectoryDevice = z.strictObject({
  device_id: DeviceId,
  key_id: KeyId,
  person: NonEmptyText.nullable(),
  role: z.enum(["authority", "bid_manager", "department_lead"]),
  status: z.enum(["active", "inactive"]),
  fingerprint_code: FingerprintCode,
});
export const DirectoryView = z.strictObject({
  serial: z.int().min(0),
  authority_code: FingerprintCode,
  devices: z.array(DirectoryDevice),
});
export const SignedDirectory = z.strictObject({
  serial: z.int().min(1),
  signed: z.array(z.int().min(0).max(255)),
});
const KeyRingHolder = z.strictObject({
  key_id: KeyId,
  /** Null until the Authority names the holder. */
  person: NonEmptyText.nullable(),
  role: z.enum(["authority", "bid_manager", "department_lead"]),
  status: z.enum(["issued", "active", "suspended", "revoked"]),
  device_id: DeviceId.nullable(),
});
export const KeyRing = z.strictObject({
  holders: z.array(KeyRingHolder),
});
export const KeyChange = z.strictObject({
  key_id: KeyId,
  removed_device: DeviceId.nullable(),
});
export const SmsEnabled = z.strictObject({
  enabled: z.boolean(),
});
export const StandbyPc = z.strictObject({
  device_id: DeviceId.nullable(),
});

export const SmsRouteKind = z.enum(["sms_android", "sms_modem", "sms_aggregator"]);
export type SmsRouteKind = z.infer<typeof SmsRouteKind>;

const RouteHealthStatus = z.enum(["unconfigured", "ok", "failed"]);

export const SmsHealth = z.strictObject({
  checked_at: UtcMillis.nullable(),
  android_gateway: RouteHealthStatus,
  modem: RouteHealthStatus,
  modem_signal: z.int().min(0).max(31).nullable(),
});
export type SmsHealth = z.infer<typeof SmsHealth>;

export const NotificationRoutes = z.strictObject({
  smtp_host: NonEmptyText.nullable(),
  smtp_port: z.int().min(1).max(65535).nullable(),
  smtp_user: NonEmptyText.nullable(),
  smtp_from: NonEmptyText.nullable(),
  smtp_password_set: z.boolean(),
  ntfy_url: NonEmptyText.nullable(),
  ntfy_token_set: z.boolean(),
  sms_url: NonEmptyText.nullable(),
  sms_user: NonEmptyText.nullable(),
  sms_password_set: z.boolean(),
  modem_port: NonEmptyText.nullable(),
  sms_order: z
    .array(SmsRouteKind)
    .length(3)
    .refine((items) => new Set(items).size === 3, "SMS routes must be unique"),
  sms_health: SmsHealth,
});

export const HeritageScope = z.strictObject({
  scope_id: NonEmptyText,
  display_name: DisplayName,
  rule: z.enum(["allow", "exclude"]),
  updated_at: UtcMillis,
});

/** The folders of past bids on this PC, and the files in them that have a password. */
export const HeritageFolders = z.strictObject({
  scopes: z.array(HeritageScope),
  locked_files: z.array(NonEmptyText),
});

export const AlertDetail = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("deadline_reminder") }),
  z.strictObject({ kind: z.literal("deadline_confirmed"), tender_title: z.string() }),
  z.strictObject({ kind: z.literal("deadline_updated"), tender_title: z.string() }),
  z.strictObject({ kind: z.literal("milestone_reminder"), milestone: z.string().nullable() }),
  z.strictObject({ kind: z.literal("section_published"), department: Department }),
  z.strictObject({ kind: z.literal("readiness_changed"), from: Band, to: Band, blocked: z.boolean() }),
  z.strictObject({ kind: z.literal("mandatory_gate_open") }),
  z.strictObject({
    kind: z.literal("addendum_updated"),
    added: z.int().min(0),
    changed: z.int().min(0),
    removed: z.int().min(0),
  }),
  z.strictObject({ kind: z.literal("missing_item_due"), brief: z.string(), due_at: UtcMillis, due_tz: TzName }),
  z.strictObject({
    kind: z.literal("release_approved"),
    tender_title: z.string(),
    release: z.strictObject({ round: z.int().min(0), insertions: z.int().min(0) }).nullable(),
  }),
  z.strictObject({ kind: z.literal("review_release"), tender_title: z.string() }),
  z.strictObject({ kind: z.literal("with_authority") }),
  z.strictObject({ kind: z.literal("key_rotated_here") }),
  z.strictObject({ kind: z.literal("tender_key_epoch"), epoch: z.int().min(1) }),
  z.strictObject({ kind: z.literal("person_removed") }),
  z.strictObject({ kind: z.literal("key_handed_over") }),
  z.strictObject({ kind: z.literal("licence_expiring"), days_left: z.int().min(0) }),
  z.strictObject({ kind: z.literal("licence_expired") }),
  z.strictObject({
    kind: z.literal("indexing_finished"),
    files_indexed: z.int().min(0),
    files_locked: z.int().min(0),
  }),
  z.strictObject({
    kind: z.literal("retention_ending"),
    tender_title: z.string(),
    ends_on: PlainDate,
    auto_delete: z.boolean(),
  }),
  z.strictObject({
    kind: z.literal("evidence_expiring"),
    clause_ref: z.string().nullable(),
    expires_on: PlainDate,
  }),
  z.strictObject({ kind: z.literal("legacy"), summary: z.string() }),
]);
export type AlertDetail = z.infer<typeof AlertDetail>;

export const InAppAlert = z.strictObject({
  code: NonEmptyText,
  detail: AlertDetail,
  created_at: UtcMillis,
});

export const InAppAlertList = z.array(InAppAlert);

const SuccessLog = z.strictObject({
  tender_id: TenderId,
  title: NonEmptyText,
  outcome: TenderOutcome,
  score_bps: BasisPoints.nullable(),
  debrief: z.string(),
  pack_loaded_at: UtcMillis.nullable(),
  first_draft_at: UtcMillis.nullable(),
  go_reached_at: UtcMillis.nullable(),
  approved_at: UtcMillis.nullable(),
  submitted_at: UtcMillis.nullable(),
  baseline_hours: z.int().min(0),
  actual_hours: z.int().min(0),
  hours_saved: z.int().min(0),
  hours_delta: z.int(),
  recorded_at: UtcMillis,
  buyer: z.string().nullable(),
  jurisdiction: z.string().nullable(),
  contract_value_band: z.string().nullable(),
  currency: z.string().nullable(),
  loss_reason_code: z.string().nullable(),
  addendum_count: z.int().min(0),
  deadline_revision_count: z.int().min(0),
  override_count: z.int().min(0),
  gate_blocks_at_submit: z.int().min(0),
});

/** What follows the close of a tender. `ends_at` is null while it is open. */
const Retention = z.strictObject({
  days: z.int().min(0),
  ends_at: UtcMillis.nullable(),
  by_itself: z.boolean(),
});

export const OperationsOverview = z.strictObject({
  tender_id: TenderId,
  tender_title: NonEmptyText,
  critical: z.boolean(),
  deadline_confirmed: z.boolean(),
  disk_encryption: DiskEncryptionStatus,
  app_lock: AppLockStatus,
  audit_chain_valid: z.boolean(),
  audit_records_verified: z.int().min(0),
  external_send_count: z.int().min(0),
  in_app_alerts: z.array(InAppAlert),
  success_log: z.array(SuccessLog),
  retention: Retention,
});

export const InterrogationAnswer = z.strictObject({
  status: z.enum(["met", "partly_met", "not_met", "not_found"]),
  req_id: ReqId.nullable(),
  clause_ref: z.string().nullable(),
  page: PageNo.nullable(),
  evidence_count: z.int().min(0),
  confidence: Confidence,
  needs_review: z.boolean(),
});

/** A tender file that the user chose. The interface knows its number and its name, never its path (C-19). */
export const ChosenFile = z.strictObject({ file_no: z.int().min(1), file_name: z.string().min(1) });

export const IngestResult = z.strictObject({
  doc_id: DocId,
  file_name: z.string().min(1),
  requirements_added: z.int().min(0),
  superseded_count: z.int().min(0),
  pages_unreadable: z.int().min(0),
});

export const IndexSummary = z.strictObject({
  files_scanned: z.int().min(0),
  files_indexed: z.int().min(0),
  files_skipped_unchanged: z.int().min(0),
  files_skipped_private: z.int().min(0),
  files_locked: z.int().min(0),
  files_failed: z.int().min(0),
  chunks_written: z.int().min(0),
});

const ModeBReadiness = z.enum([
  "not_in_this_build",
  "locked_mode_a",
  "unconfigured",
  "unverified",
  "missing_api_key",
  "ready",
]);

export const ModeBStatus = z.strictObject({
  readiness: ModeBReadiness,
  mode_a_lock: z.boolean(),
  contract_verified: z.boolean(),
  provider_name: z.string().nullable(),
  base_url: z.string().nullable(),
  model: z.string().nullable(),
  contract_verified_at: UtcMillis.nullable(),
  has_api_key: z.boolean(),
  external_send_count: z.int().min(0),
});

export const OnlineDraftReason = z.enum(["insufficient_local", "outdated_local", "flawed_local"]);

export const OnlineDraftPreview = z.strictObject({
  tender_id: TenderId,
  req_id: ReqId,
  reason: OnlineDraftReason,
  provider_name: z.string().nullable(),
  model: z.string().nullable(),
  redacted_excerpt: z.string(),
  excerpt_hash: Sha256Hex,
  redactions: z.int().min(0),
  includes_never_send_item: z.boolean(),
  blocked_reason: z.enum(["mode_a_locked", "provider_not_verified", "missing_api_key", "never_send_item"]).nullable(),
});

export const OnlineDraftResult = z.strictObject({
  tender_id: TenderId,
  req_id: ReqId,
  reason: OnlineDraftReason,
  provider_name: NonEmptyText,
  model: NonEmptyText,
  origin_label: NonEmptyText,
  draft_text: NonEmptyText,
  caveats: z.array(z.string()),
  excerpt_hash: Sha256Hex,
  redactions: z.int().min(0),
  suggestion_id: SuggestionId.nullable(),
});

const WorkpackTransportMode = z.enum(["hosted_api", "shared_folder"]);

export const WorkpackSummary = z.strictObject({
  tender_id: TenderId,
  title: NonEmptyText,
  buyer: z.string().nullable(),
  reference_no: z.string().nullable(),
  jurisdiction: z.string().nullable(),
  status: TenderStatus,
  critical: z.boolean(),
  key_epoch: z.int().min(1),
  published_sections: z.int().min(0),
  total_sections: z.int().min(0),
  published_versions: z.int().min(0),
  /** The sections the signed-in key owns. */
  my_departments: z.array(Department),
  created_at: UtcMillis,
});

export const SectionOwners = z.strictObject({
  /** False once the Authority holds the draft, for anyone else, and for everyone after submission. */
  can_change: z.boolean(),
  owners: z.array(
    z.strictObject({
      department: Department,
      key_id: KeyId,
      person: NonEmptyText,
      /** False for someone who has no PC in use any more: the section needs another owner. */
      active: z.boolean(),
    }),
  ),
  people: z.array(z.strictObject({ key_id: KeyId, person: NonEmptyText, role: Role })),
});

export const WorkpacksOverview = z.strictObject({
  transport_mode: WorkpackTransportMode,
  current_tender_id: TenderId.nullable(),
  workpacks: z.array(WorkpackSummary),
});

export const WorkpackSyncResult = z.strictObject({
  sync: SyncStatus,
  pushed_objects: z.int().min(0),
  pulled_events: z.int().min(0),
  pulled_sections: z.int().min(0),
  failed_workpacks: z.int().min(0),
  offline: z.boolean(),
});

export const SectionDraft = z.strictObject({
  tender_id: TenderId,
  section_id: SectionId,
  department: Department,
  version_id: VersionId,
  seq: z.int().min(1),
  created_at: UtcMillis,
  sha256: Sha256Hex,
  size_bytes: z.int().min(1),
  extension: z.string().regex(/^[a-z]{3,4}$/),
  content_base64: z.string().min(1),
});

export const CalendarIcs = NonEmptyText;
export const AuditLogJson = NonEmptyText;

export const AuthorityStatus = z.strictObject({ visible: z.boolean() });
export const OrganisationNames = z.strictObject({
  names: z.array(NonEmptyText),
  /** The other clients. */
  clients: z.array(NonEmptyText),
});
export const WinDraft = z.strictObject({
  summary: z.string(),
  themes: z.array(z.string()),
  sources: z.array(z.string()),
  unread: z.array(Department),
});
const LayoutAsk = z.discriminatedUnion("rule", [
  /** Null when the rule gives no number that the app can read. */
  z.strictObject({ rule: z.literal("page_limit"), at_most: z.int().min(1).nullable() }),
  z.strictObject({ rule: z.literal("file_naming") }),
  /** Null when the rule asks for several forms by number. */
  z.strictObject({ rule: z.literal("required_form"), name: NonEmptyText.nullable() }),
  z.strictObject({ rule: z.literal("order") }),
]);
const LayoutRule = z.strictObject({
  asks: LayoutAsk,
  found_in: z.discriminatedUnion("place", [
    z.strictObject({ place: z.literal("tender"), document: NonEmptyText, page: PageNo }),
    z.strictObject({ place: z.literal("library"), source: NonEmptyText }),
  ]),
  quote: NonEmptyText,
  /** The drafts break it. Otherwise a person checks it, because the app cannot tell. */
  is_broken: z.boolean(),
});
export const LayoutCheck = z.strictObject({
  rules: z.array(LayoutRule),
  /** How many rules the drafts break. The list can hold fewer. */
  broken: z.int().min(0),
  /** How many more rules there are than the list holds. */
  left_out: z.int().min(0),
  /** About how many pages the drafts make that the app can read. */
  pages: z.int().min(0),
  unread: z.array(Department),
  has_every_file: z.boolean(),
  /** The country that the tender names. */
  jurisdiction: z.string().nullable(),
  /** The library also has rules of these countries, and they are not in the list. */
  other_jurisdictions: z.array(NonEmptyText),
});
export const Licence = z.strictObject({
  state: z.enum(["no_vendor_key", "not_installed", "current", "expires_soon", "expired", "refused"]),
  package: z.enum(["core", "extended"]).nullable(),
  expires_at: UtcMillis.nullable(),
  activation_code: NonEmptyText.nullable(),
});
export type Licence = z.infer<typeof Licence>;

export const UpdateOffer = z.strictObject({
  state: z.enum(["no_server", "up_to_date", "available", "installed"]),
  current_version: NonEmptyText,
  version: NonEmptyText.nullable(),
});
export type UpdateOffer = z.infer<typeof UpdateOffer>;

export const DiagnosticLog = z.strictObject({
  app_version: NonEmptyText,
  os: NonEmptyText,
  lines: z.array(z.string()),
});

export const LibraryNotice = z.strictObject({
  version: z.int().min(1),
  source_count: z.int().min(1),
  published_on: PlainDate,
  library_sha256: Sha256Hex,
});
export type LibraryNotice = z.infer<typeof LibraryNotice>;
/** Version 0 means that no library is installed on this PC. */
export const InstalledLibrary = z.strictObject({
  version: z.int().min(0),
  sources: z.array(LibrarySource),
  newer_available: LibraryNotice.nullable(),
});
export const MailHit = z.strictObject({ subject: z.string().nullable(), excerpt: z.string() });
export const QualityLearning = z.strictObject({
  submissions: z.int().min(0),
  recurring: z.array(Recurring),
});

const WinShare = z.strictObject({
  won: z.int().min(0),
  bids: z.int().min(0),
  rate_bp: BasisPoints,
  /** The 95% interval that so few bids leave open. */
  low_bp: BasisPoints,
  high_bp: BasisPoints,
});
const compared = {
  with: WinShare,
  without: WinShare,
  /** False when chance alone can explain the difference. */
  clear: z.boolean(),
  in_this_bid: z.boolean(),
};
const Pattern = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.enum(["buyer", "country", "value"]), name: NonEmptyText, ...compared }),
  z.strictObject({
    kind: z.enum(["ready_at_release", "open_gate", "met_by_reason", "addenda", "deadline_moved"]),
    ...compared,
  }),
]);
export const WinningHistory = z.strictObject({
  decided: z.int().min(0),
  won: z.int().min(0),
  /** Null while too few bids are decided. */
  share: WinShare.nullable(),
  patterns: z.array(Pattern),
  lost_because: z.array(z.strictObject({ reason: LossReason, bids: z.int().min(1) })),
  /** Null until enough of the bids have a debrief. */
  words: z.strictObject({ won: z.array(z.string()), lost: z.array(z.string()) }).nullable(),
});
const ProvenSetItem = z.strictObject({ file_name: NonEmptyText, note: z.string() });
export const ProvenSet = z.strictObject({ items: z.array(ProvenSetItem) });
/** A Proven Set someone handed over. The name is null until the Authority names its holder. */
export const HandedOver = z.strictObject({
  person: NonEmptyText.nullable(),
  handed_at: UtcMillis,
  items: z.array(ProvenSetItem),
});
export type AuthorityStatus = z.infer<typeof AuthorityStatus>;
export type OrganisationNames = z.infer<typeof OrganisationNames>;
export type WinDraft = z.infer<typeof WinDraft>;
export type LayoutCheck = z.infer<typeof LayoutCheck>;
export type LayoutRule = LayoutCheck["rules"][number];
export type InstalledLibrary = z.infer<typeof InstalledLibrary>;
export type MailHit = z.infer<typeof MailHit>;
export type LossReason = z.infer<typeof LossReason>;
export type Recurring = z.infer<typeof Recurring>;
export type QualityLearning = z.infer<typeof QualityLearning>;
export type WinningHistory = z.infer<typeof WinningHistory>;
export type ProvenSet = z.infer<typeof ProvenSet>;
export type HandedOver = z.infer<typeof HandedOver>;
export type ExportFormat = "csv" | "json";
export type DatasetKind = "synthetic" | "pilot";
export type Reuse = z.infer<typeof Reuse>;
export type MatchRatingAck = z.infer<typeof MatchRatingAck>;
export type BlindSheet = z.infer<typeof BlindSheet>;
export type Evaluator = z.infer<typeof Evaluator>;
export type SignedAnalyticsBundle = z.infer<typeof SignedAnalyticsBundle>;

export type ErrorCode = z.infer<typeof ErrorCode>;
export type ThisPc = z.infer<typeof ThisPc>;
export type CodeSymbols = z.infer<typeof CodeSymbols>;
export type ReqId = z.infer<typeof ReqId>;
export type SuggestionId = z.infer<typeof SuggestionId>;
export type Department = z.infer<typeof Department>;
export type RequirementStatus = z.infer<typeof RequirementStatus>;
export type EvidenceForm = z.infer<typeof EvidenceForm>;
export type Sha256Hex = z.infer<typeof Sha256Hex>;
export type NormalizedBbox = z.infer<typeof NormalizedBbox>;
export type SourceCrop = z.infer<typeof SourceCrop>;
export type SourcePage = z.infer<typeof SourcePage>;
export type ReadinessDetail = z.infer<typeof ReadinessDetail>;
export type FinalPolish = z.infer<typeof FinalPolish>;
export type SuggestionDraft = z.infer<typeof SuggestionDraft>;
export type BidPackSaved = z.infer<typeof BidPackSaved>;
export type Suggestion = FinalPolish["suggestions"][number];
export type AlertsDelivery = z.infer<typeof AlertsDelivery>;
export type NotificationSettings = z.infer<typeof NotificationSettings>;
export type ScheduledAlert = AlertsDelivery["schedule"][number];
export type PilotMetrics = z.infer<typeof PilotMetrics>;
export type HeritageSearch = z.infer<typeof HeritageSearch>;
export type HeritageHit = HeritageSearch["hits"][number];
export type LibraryPassage = HeritageSearch["library"][number];
export type OfferedPassages = z.infer<typeof OfferedPassages>;
export type OfferedPassage = OfferedPassages["offers"][number];
export type TenderOutcome = z.infer<typeof TenderOutcome>;
export type LockAction = z.infer<typeof LockAction>;
export type AppLockStatus = z.infer<typeof AppLockStatus>;
export type HeritageFolders = z.infer<typeof HeritageFolders>;
export type HeritageScope = z.infer<typeof HeritageScope>;
export type Recovered = z.infer<typeof Recovered>;
export type RecoveryKit = z.infer<typeof RecoveryKit>;
export type KitInForce = z.infer<typeof KitInForce>;
export type WorkPackPlace = z.infer<typeof WorkPackPlace>;
export type TakeOverProposal = z.infer<typeof TakeOverProposal>;
export type CeremonyAck = z.infer<typeof CeremonyAck>;
export type DirectoryView = z.infer<typeof DirectoryView>;
export type SignedDirectory = z.infer<typeof SignedDirectory>;
export type KeyRing = z.infer<typeof KeyRing>;
export type KeyChange = z.infer<typeof KeyChange>;
export type SmsEnabled = z.infer<typeof SmsEnabled>;
export type StandbyPc = z.infer<typeof StandbyPc>;
export type NotificationRoutes = z.infer<typeof NotificationRoutes>;
export type InAppAlert = z.infer<typeof InAppAlert>;
export type OperationsOverview = z.infer<typeof OperationsOverview>;
export type InterrogationAnswer = z.infer<typeof InterrogationAnswer>;
export type ChosenFile = z.infer<typeof ChosenFile>;
export type IngestResult = z.infer<typeof IngestResult>;
export type IndexSummary = z.infer<typeof IndexSummary>;
export type ModeBStatus = z.infer<typeof ModeBStatus>;
export type OnlineDraftReason = z.infer<typeof OnlineDraftReason>;
export type OnlineDraftPreview = z.infer<typeof OnlineDraftPreview>;
export type OnlineDraftResult = z.infer<typeof OnlineDraftResult>;
export type VersionId = z.infer<typeof VersionId>;
export type WorkpackSummary = z.infer<typeof WorkpackSummary>;
export type SectionOwners = z.infer<typeof SectionOwners>;
export type WorkpacksOverview = z.infer<typeof WorkpacksOverview>;
export type WorkpackSyncResult = z.infer<typeof WorkpackSyncResult>;
export type SectionDraft = z.infer<typeof SectionDraft>;
