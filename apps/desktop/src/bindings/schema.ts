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
const ReqId = uuid7.brand<"ReqId">();
const KeyId = uuid7.brand<"KeyId">();
export const DocId = uuid7.brand<"DocId">();
const OrgId = uuid7.brand<"OrgId">();
const VersionId = hashName.brand<"VersionId">();
const MissingItemId = uuid7.brand<"MissingItemId">();
const EvidenceId = uuid7.brand<"EvidenceId">();
const DeviceId = uuid7.brand<"DeviceId">();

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
const Sha256Hex = z.string().regex(/^[0-9a-f]{64}$/);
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
const Department = z.enum(["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"]);
const TenderStatus = z.enum(["draft", "open", "with_authority", "approved", "submitted", "closed", "shredded"]);
const SectionStatus = z.enum(["not_started", "drafting", "published", "with_authority", "reviewed"]);
const RequirementKind = z.enum(["requirement", "returnable_document", "format_rule"]);
const RequirementStatus = z.enum(["extracted", "assigned", "in_progress", "met", "partly_met", "not_met", "not_found"]);
const Confidence = z.enum(["low", "medium", "high"]);
const EvidenceForm = z.enum(["extract", "whole_file"]);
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

export type ErrorCode = z.infer<typeof ErrorCode>;
export type ThisPc = z.infer<typeof ThisPc>;
export type CodeSymbols = z.infer<typeof CodeSymbols>;
