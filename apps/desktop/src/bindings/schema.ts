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
const SectionId = uuid7.brand<"SectionId">();
export const ReqId = uuid7.brand<"ReqId">();
const KeyId = uuid7.brand<"KeyId">();
export const DocId = uuid7.brand<"DocId">();
const OrgId = uuid7.brand<"OrgId">();
const VersionId = hashName.brand<"VersionId">();
const MissingItemId = uuid7.brand<"MissingItemId">();
const EvidenceId = uuid7.brand<"EvidenceId">();
const DeviceId = uuid7.brand<"DeviceId">();
export const SuggestionId = uuid7.brand<"SuggestionId">();
const MilestoneId = uuid7.brand<"MilestoneId">();
const AlertId = uuid7.brand<"AlertId">();
const AttemptId = uuid7.brand<"AttemptId">();
const HitId = uuid7.brand<"HitId">();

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
const Score = z.enum(["zero", "half", "full"]);
const ScoreReason = z.enum([
  "met_with_evidence",
  "met_by_authority_reason",
  "met_but_evidence_expired",
  "met_without_evidence",
  "partly_met",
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
const Outcome = z.enum(["won", "lost", "withdrawn", "no_decision"]);
const KeyStatus = z.enum(["issued", "active", "suspended", "revoked"]);

export const Deadline = z.strictObject({ at: UtcMillis, tz: TzName });

const ConfirmedDeadline = z.strictObject({
  deadline: Deadline,
  submission_method: NonEmptyText,
  confirmed_by: KeyId,
  confirmed_at: UtcMillis,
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

// serde's external tagging: {"replaced_by": "<id>"} or "withdrawn".
const Supersession = z.union([z.strictObject({ replaced_by: ReqId }), z.literal("withdrawn")]);

const Requirement = z.strictObject({
  req_id: ReqId,
  doc_id: DocId,
  section_id: SectionId,
  shared_with: z.array(SectionId),
  clause_ref: z.string().nullable(),
  page: PageNo,
  quote: NonEmptyText,
  kind: RequirementKind,
  mandatory: z.boolean(),
  pass_fail: z.boolean(),
  condition: z.string().nullable(),
  weight: Weight,
  confidence: Confidence.nullable(),
  status: RequirementStatus,
  override_reason: NonEmptyText.nullable(),
  evidence: z.array(EvidenceRef),
  superseded: Supersession.nullable(),
  extracted_at: UtcMillis,
});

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
  due_date: PlainDate.nullable(),
};
// MissingItemStatus is flattened into the item with its "status" tag.
const MissingItem = z.discriminatedUnion("status", [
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
  blocks_gate: z.boolean(),
});

const BandThresholds = z
  .strictObject({ go_bp: z.int().min(0).max(10_000), intermediate_bp: z.int().min(0).max(10_000) })
  .refine((t) => t.intermediate_bp < t.go_bp, "bands out of order");

// The core sends Tally::basis_points() (rounded down) next to the band, because the raw
// u64 tally can exceed what a JavaScript number holds exactly. The interface never scores.
const BasisPoints = z.int().min(0).max(10_000);

const SectionReadinessWire = z.strictObject({
  section_id: SectionId,
  basis_points: BasisPoints.nullable(),
  band: Band.nullable(),
  gate_open: z.int().min(0),
  lines: z.array(ScoreLine),
});

const TenderReadinessWire = z.strictObject({
  basis_points: BasisPoints.nullable(),
  band: Band.nullable(),
  blocked: z.boolean(),
  sections: z.array(SectionReadinessWire),
  computed_at: UtcMillis,
  thresholds: BandThresholds,
});

type BandName = z.infer<typeof Band>;
/** A score the core computed. `null` means nothing to score, which is never GO. */
export type Scored = { basis_points: number; band: BandName } | null;

function bandFor(basisPoints: number, t: z.infer<typeof BandThresholds>): BandName {
  if (basisPoints >= t.go_bp) return "go";
  return basisPoints >= t.intermediate_bp ? "intermediate" : "no_go";
}

// Refuses a reply whose band disagrees with its own score and thresholds. Exact, because
// floor(earned * 10000 / possible) >= bp holds exactly when earned * 10000 >= bp * possible.
function scored(
  raw: { basis_points: number | null; band: BandName | null },
  t: z.infer<typeof BandThresholds>,
): Scored | "inconsistent" {
  if (raw.basis_points === null || raw.band === null) {
    return raw.basis_points === raw.band ? null : "inconsistent";
  }
  return bandFor(raw.basis_points, t) === raw.band
    ? { basis_points: raw.basis_points, band: raw.band }
    : "inconsistent";
}

function checkedSection(s: z.infer<typeof SectionReadinessWire>, t: z.infer<typeof BandThresholds>) {
  const score = scored(s, t);
  if (score === "inconsistent") return { refusal: "section band disagrees with its score" };
  if (s.gate_open !== s.lines.filter((l) => l.blocks_gate).length) return { refusal: "open gates disagree with lines" };
  return { section: { section_id: s.section_id, score, gate_open: s.gate_open, lines: s.lines } };
}

function refuse(ctx: z.RefinementCtx, input: unknown, message: string): never {
  ctx.issues.push({ code: "custom", message, input });
  return z.NEVER;
}

const TenderReadiness = TenderReadinessWire.transform((raw, ctx) => {
  const overall = scored(raw, raw.thresholds);
  if (overall === "inconsistent") return refuse(ctx, raw, "overall band disagrees with its score");
  const sections = [];
  for (const s of raw.sections) {
    const checked = checkedSection(s, raw.thresholds);
    if ("refusal" in checked) return refuse(ctx, raw, checked.refusal);
    sections.push(checked.section);
  }
  if (raw.blocked !== raw.sections.some((s) => s.gate_open > 0)) {
    return refuse(ctx, raw, "blocked disagrees with open gates");
  }
  return { score: overall, blocked: raw.blocked, sections, computed_at: raw.computed_at, thresholds: raw.thresholds };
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

export const AuthorityDesk = z.strictObject({
  tender: Tender,
  readiness: TenderReadiness,
  sections: z.array(Section),
  requirements: z.array(Requirement),
  missing_items: z.array(MissingItem),
  key_holders: z.array(KeyHolder),
});

export const SectionWorkspace = z
  .strictObject({
    tender: Tender,
    section: Section,
    readiness: SectionReadinessWire,
    thresholds: BandThresholds,
    requirements: z.array(Requirement),
    documents: z.array(TenderDocument),
    material: z.array(Material),
  })
  .transform((raw, ctx) => {
    const checked = checkedSection(raw.readiness, raw.thresholds);
    if ("refusal" in checked) return refuse(ctx, raw, checked.refusal);
    if (checked.section.section_id !== raw.section.section_id) {
      return refuse(ctx, raw, "readiness is for another section");
    }
    return { ...raw, readiness: checked.section };
  });

export type TenderId = z.infer<typeof TenderId>;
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
]);
export const CommandError = z.strictObject({ code: ErrorCode, message: z.string() });

const Pass = z.strictObject({
  at: UtcMillis,
  n_17: z.boolean(),
  n_19: z.boolean(),
  succession_unchecked: z.int().nonnegative(),
  failure: CommandError.nullable(),
});

export const SyncStatus = z.strictObject({
  last_synced_at: UtcMillis.nullable(),
  online: z.boolean(),
  last_pass: Pass.nullable(),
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
const FingerprintCode = z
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

const SourceClause = z.strictObject({
  req_id: ReqId,
  clause_ref: z.string().nullable(),
  quote: NonEmptyText,
  mandatory: z.boolean(),
  pass_fail: z.boolean(),
  status: RequirementStatus,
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
  page_excerpt: NonEmptyText,
});

const MilestoneView = z.strictObject({
  milestone_id: MilestoneId,
  label: NonEmptyText,
  due_at: UtcMillis,
  department: Department.nullable(),
});

const ReadinessPoint = z.strictObject({
  at: UtcMillis,
  basis_points: BasisPoints,
  gate_open: z.int().min(0),
  label: NonEmptyText,
});

const DeadlineChangeView = z.strictObject({
  from_at: UtcMillis,
  from_tz: TzName,
  to_at: UtcMillis,
  to_tz: TzName,
  reason: NonEmptyText,
  changed_at: UtcMillis,
});

export const ReadinessDetail = z.strictObject({
  documents: z.array(TenderDocument),
  milestones: z.array(MilestoneView),
  trend: z.array(ReadinessPoint),
  deadline_changes: z.array(DeadlineChangeView),
});

const SuggestionOrigin = z.enum(["own_record", "external"]);
const SuggestionState = z.enum(["proposed", "passed_checks", "failed_checks", "accepted", "rejected", "released"]);

const SuggestionChecks = z.strictObject({
  freshness: z.boolean(),
  confidentiality: z.boolean(),
  consistency: z.boolean(),
  coverage: z.boolean(),
});

const SuggestionSource = z.strictObject({
  source_ref: DisplayName,
  title: DisplayName,
  doc_id: DocId.nullable(),
  page: PageNo.nullable(),
  doc_date: PlainDate.nullable(),
  stale: z.boolean(),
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
});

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
    refusal_reason: NonEmptyText.nullable(),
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

export const FinalPolish = z
  .strictObject({
    tender_id: TenderId,
    tender_title: NonEmptyText,
    tender_status: TenderStatus,
    round: z.int().min(1),
    blocked: z.boolean(),
    open_gates: z.int().min(0),
    overall_basis_points: BasisPoints.nullable(),
    overall_band: Band.nullable(),
    suggestions: z.array(SuggestionView),
  })
  .superRefine((view, ctx) => {
    if (view.blocked !== view.open_gates > 0) {
      ctx.addIssue({ code: "custom", message: "blocked must match whether open_gates > 0" });
    }
    if ((view.overall_basis_points === null) !== (view.overall_band === null)) {
      ctx.addIssue({ code: "custom", message: "overall_basis_points and overall_band must both be present or null" });
    }
  });

const AlertCode = z.enum(["N-01", "N-03", "N-04", "N-17", "N-19"]);
const AlertChannel = z.enum(["in_app", "os", "ics", "email", "push", "sms"]);
const AlertScheduleStatus = z.enum(["scheduled", "sent", "delivered", "failed", "deferred_quiet", "cancelled"]);
const DeliveryOutcome = z.enum(["sent", "delivered", "failed", "escalated_desk"]);

const ScheduledAlert = z.strictObject({
  alert_id: AlertId,
  code: AlertCode,
  label: NonEmptyText,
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
  n_17: z.boolean(),
  n_19: z.boolean(),
  clock_offset_minutes: z.int().nullable(),
  succession_unchecked: z.int().min(0),
  workpack_store_mode: NonEmptyText,
  last_pass_failure: ErrorCode.nullable(),
});

export const AlertsDelivery = z.strictObject({
  tender_id: TenderId,
  tender_title: NonEmptyText,
  critical: z.boolean(),
  deadline: Deadline.nullable(),
  quiet_hours_start: NonEmptyText,
  quiet_hours_end: NonEmptyText,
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

const EvaluatorAgreement = z.strictObject({
  tender_label: NonEmptyText,
  rail_basis_points: BasisPoints,
  rail_band: Band,
  blind_evaluator_basis_points: BasisPoints,
  blind_evaluator_band: Band,
  gates_matched: z.boolean(),
  delta_bp: z.int(),
});

const BenchmarkRun = z.strictObject({
  fixture_id: NonEmptyText,
  mode: NonEmptyText,
  requirements_scored: z.int().min(0),
  confident_wrong_met: z.int().min(0),
  decoy_passed: z.int().min(0),
  decoy_total: z.int().min(0),
  median_tok_s_hundredths: z.int().min(0).nullable(),
  peak_rss_mib: z.int().min(0).nullable(),
  measured_on: PlainDate,
});

const ModelInventory = z.strictObject({
  name: DisplayName,
  role: NonEmptyText,
  licence: NonEmptyText,
  pin_state: z.enum(["pinned", "unpinned"]),
  sha256_prefix: NonEmptyText.nullable(),
  size_mb: z.int().min(0).nullable(),
  status_note: NonEmptyText,
});

export const PilotMetrics = z.strictObject({
  dataset_kind: z.enum(["synthetic", "pilot"]),
  dataset_note: NonEmptyText,
  useful_forgotten: z.array(DepartmentUseful),
  evaluator_agreement: z.array(EvaluatorAgreement),
  benchmark_runs: z.array(BenchmarkRun),
  models: z.array(ModelInventory),
});

const HeritageHit = z
  .strictObject({
    hit_id: HitId,
    title: DisplayName,
    excerpt: NonEmptyText,
    origin: SuggestionOrigin,
    ownership: z.enum(["ours", "not_ours"]),
    source: NonEmptyText.nullable(),
    jurisdiction: z.string().nullable(),
    effective_date: PlainDate.nullable(),
    doc_date: PlainDate.nullable(),
    expires_on: PlainDate.nullable(),
    stale: z.boolean(),
    page: PageNo.nullable(),
    rrf_score_bp: BasisPoints,
    lexical_rank: z.int().min(1).nullable(),
    semantic_rank: z.int().min(1).nullable(),
    content_hash: Sha256Hex,
  })
  .superRefine((hit, ctx) => {
    if (hit.origin === "external" && hit.source === null) {
      ctx.addIssue({ code: "custom", message: "external heritage hit must name its source" });
    }
  });

export const HeritageSearch = z.strictObject({
  engine: NonEmptyText,
  query: z.string(),
  hits: z.array(HeritageHit),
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

export const HeritageScope = z.strictObject({
  scope_id: NonEmptyText,
  display_name: DisplayName,
  rule: z.enum(["allow", "exclude"]),
  updated_at: UtcMillis,
});

const InAppAlert = z.strictObject({
  code: NonEmptyText,
  summary: NonEmptyText,
  created_at: UtcMillis,
});

const SuccessLog = z.strictObject({
  tender_id: TenderId,
  title: NonEmptyText,
  outcome: TenderOutcome,
  score_bps: BasisPoints.nullable(),
  debrief: z.string(),
  baseline_hours: z.int().min(0),
  actual_hours: z.int().min(0),
  hours_saved: z.int().min(0),
  recorded_at: UtcMillis,
});

export const OperationsOverview = z.strictObject({
  tender_id: TenderId,
  tender_title: NonEmptyText,
  critical: z.boolean(),
  deadline_confirmed: z.boolean(),
  disk_encryption: DiskEncryptionStatus,
  app_lock: AppLockStatus,
  activation_challenge: NonEmptyText,
  audit_chain_valid: z.boolean(),
  external_send_count: z.int().min(0),
  heritage_scopes: z.array(HeritageScope),
  locked_files: z.array(NonEmptyText),
  in_app_alerts: z.array(InAppAlert),
  success_log: z.array(SuccessLog),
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

export const IngestResult = z.strictObject({
  doc_id: DocId,
  requirements_added: z.int().min(0),
  superseded_count: z.int().min(0),
});

export const IndexSummary = z.strictObject({
  files_scanned: z.int().min(0),
  files_indexed: z.int().min(0),
  files_skipped_unchanged: z.int().min(0),
  files_skipped_private: z.int().min(0),
  files_locked: z.int().min(0),
  chunks_written: z.int().min(0),
});

export const CalendarIcs = NonEmptyText;
export const AuditLogJson = NonEmptyText;

export type ErrorCode = z.infer<typeof ErrorCode>;
export type ThisPc = z.infer<typeof ThisPc>;
export type CodeSymbols = z.infer<typeof CodeSymbols>;
export type ReqId = z.infer<typeof ReqId>;
export type SuggestionId = z.infer<typeof SuggestionId>;
export type Department = z.infer<typeof Department>;
export type RequirementStatus = z.infer<typeof RequirementStatus>;
export type EvidenceForm = z.infer<typeof EvidenceForm>;
export type Sha256Hex = z.infer<typeof Sha256Hex>;
export type SourcePage = z.infer<typeof SourcePage>;
export type ReadinessDetail = z.infer<typeof ReadinessDetail>;
export type FinalPolish = z.infer<typeof FinalPolish>;
export type Suggestion = FinalPolish["suggestions"][number];
export type AlertsDelivery = z.infer<typeof AlertsDelivery>;
export type ScheduledAlert = AlertsDelivery["schedule"][number];
export type PilotMetrics = z.infer<typeof PilotMetrics>;
export type HeritageSearch = z.infer<typeof HeritageSearch>;
export type HeritageHit = HeritageSearch["hits"][number];
export type TenderOutcome = z.infer<typeof TenderOutcome>;
export type LockAction = z.infer<typeof LockAction>;
export type AppLockStatus = z.infer<typeof AppLockStatus>;
export type HeritageScope = z.infer<typeof HeritageScope>;
export type OperationsOverview = z.infer<typeof OperationsOverview>;
export type InterrogationAnswer = z.infer<typeof InterrogationAnswer>;
export type IngestResult = z.infer<typeof IngestResult>;
export type IndexSummary = z.infer<typeof IndexSummary>;
