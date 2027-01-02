// An in-memory core for tests and `pnpm dev`. It answers the same commands as the Rust core
// with wire-shaped JSON, so every reply still goes through the Zod contract in api.ts.
// The tender, people and organisations below are fictional.
import { z } from "zod";
import type { Transport } from "./api";
import {
  binds,
  countingAsRead,
  countingOf,
  counts,
  decidingScore,
  isAsked,
  isEasedByAuthority,
  isGate,
  QUARTERS,
  readAs,
} from "./gates";
import { componentName, names, readComponents } from "./sample-components";
import {
  buildSourcePage,
  QUIET_PASS,
  sampleAlertsDelivery,
  sampleDocuments,
  sampleFinalPolish,
  sampleHeritageCorpus,
  sampleMaterialByDept,
  samplePilotMetrics,
  sampleReadinessDetail,
} from "./sample-data";
import { pastRow, SAMPLE_PAST, sampleQuality, sampleWinningHistory } from "./sample-learning";
import { layoutReply, libraryPassages, libraryReply, SAMPLE_LIBRARY, type WireLibrary } from "./sample-library";
import {
  clauseStands,
  decidedText,
  insertionsOf,
  inTheBid,
  type LeadClaim,
  polishReply,
  recordChange,
  recordClaim,
  traceRelease,
  traceReply,
  traceSample,
  type WireChange,
  type WireFinalPolish,
  wipeTracedSources,
} from "./sample-trace";
import type {
  AlertDetail,
  AlertsDelivery,
  AuthorityDesk,
  Binding,
  BlindSheet,
  Counting,
  Department,
  ErrorCode,
  EvidenceForm,
  HeritageFolders,
  HeritageSearch,
  ItemCounts,
  Licence,
  LossReason,
  ModeBStatus,
  OfferedPassages,
  OnlineDraftReason,
  OperationsOverview,
  PilotMetrics,
  ReadinessDetail,
  RequirementStatus,
  Reuse,
  SectionDraft,
  SectionWorkspace,
  Session,
  SmsHealth,
  SmsRouteKind,
  SuggestionDraft,
  SyncStatus,
  TenderOutcome,
  ThisPc,
  UpdateOffer,
  WorkPackPlace,
  WorkpackSummary,
} from "./schema";
import { bandFor, CRITICAL_WEIGHT, standingOf } from "./schema";

type WireSession = z.input<typeof Session>;
type WireSync = z.input<typeof SyncStatus>;
type WireDesk = z.input<typeof AuthorityDesk>;
type WireSection = z.input<typeof SectionWorkspace>;
type WireReadinessDetail = z.input<typeof ReadinessDetail>;
type WireSuggestion = WireFinalPolish["suggestions"][number];
type WireDraftGap = Extract<z.input<typeof SuggestionDraft>["outcome"], { result: "gap" }>;
type WireAlertsDelivery = z.input<typeof AlertsDelivery>;
type WirePilotMetrics = z.input<typeof PilotMetrics>;
type WireBlindSheet = z.input<typeof BlindSheet>;
type WireFolders = z.input<typeof HeritageFolders>;
type WireOperations = z.input<typeof OperationsOverview>;
type WireModeBStatus = z.input<typeof ModeBStatus>;
type WireWorkpackSummary = z.input<typeof WorkpackSummary>;
type WireSectionDraft = z.input<typeof SectionDraft>;
type WireSmsHealth = z.input<typeof SmsHealth>;
type WireHeritageHit = z.input<typeof HeritageSearch>["hits"][number];
type WireRequirement = WireDesk["requirements"][number];
type WireSectionReadiness = WireDesk["readiness"]["sections"][number];
type WireLine = WireSectionReadiness["lines"][number];

export interface MemoryWorld {
  session: WireSession;
  sync: WireSync;
  desk: WireDesk;
  /** Keyed by section ID. The core answers `my_section` only for one the signed-in key owns. */
  sections: Record<string, WireSection>;
  readinessDetail: WireReadinessDetail;
  finalPolish: WireFinalPolish;
  /** Every change by hand, the newest first. */
  trace: WireChange[];
  /** What the leads claimed, the oldest first. */
  claims: LeadClaim[];
  alertsDelivery: Omit<WireAlertsDelivery, "sync_integrity">;
  /** Against the other PCs that wrote in the last day. `null` when none did. */
  clockOffsetMinutes: number | null;
  notificationSettings: {
    email: string | null;
    push_endpoint: string | null;
    sms_number: string | null;
    time_zone: string;
    /** Null until somebody saves. Then the role decides, as in the core. */
    bid_manager: boolean | null;
  };
  pilotMetrics: WirePilotMetrics;
  /** The largest gap that the people agreed on. The first pack for an evaluator fixes it. */
  blindGaps?: Record<number, number>;
  /** The score sheet that the next file dialog gives, or null when the person closes it. */
  pickedSheet?: WireBlindSheet | null;
  heritageFolders: WireFolders;
  operations: WireOperations;
  sectionAlerts?: { code: string; detail: AlertDetail; created_at: number }[];
  modeB: WireModeBStatus;
  pendingModeBPreview?: {
    reqId: string;
    reason: OnlineDraftReason;
    redactedExcerpt: string;
    excerptHash: string;
    redactions: number;
  } | null;
  appLockPasscode: string | null;
  /** The PCs a take-over proposal lists as first seen after the loss. */
  takeOverReview?: string[];
  heritageCorpus: Record<Department, WireHeritageHit[]>;
  /** What the Bid Manager offers to the Authority, the latest first. */
  offers?: z.input<typeof OfferedPassages>["offers"];
  /** Taken back. The same words get the same ID when they are offered again, because a suggestion can rest on them. */
  withdrawnOffers?: z.input<typeof OfferedPassages>["offers"];
  /** The content of the file that an offer or a suggestion comes from, by the ID of either. */
  contentOf?: Record<string, string>;
  /** The shared folder is out of reach, so the Authority does not know of the last change. */
  offersUnsent?: boolean;
  /** True when the organisation uses the hosted Work Pack service. */
  isHosted?: boolean;
  /** Empty until the Authority enters them, and then nobody can tell whose a file is. */
  organisationNames: string[];
  /** The other clients that the Authority entered. */
  clientNames?: string[];
  /** What a person on this PC allowed for a file, by its content. */
  reuseAllowed?: Record<string, z.input<typeof Reuse>["allowed"]>;
  /** Tender-zone calendar day used when evaluating evidence expiry during interactive updates. */
  today: string;
  enrolment?: { refusal: ErrorCode | null };
  gaps?: {
    withAuthorityVisible: boolean;
    proven: { file_name: string; note: string }[];
    archive: { person: string | null; handed_at: number; items: { file_name: string; note: string }[] }[];
  };
  /** The Reference Library on this PC, each source with its text. */
  library?: WireLibrary;
  libraryNotice?: import("./schema").LibraryNotice | null;
  libraryCheckFails?: boolean;
  /** Published section draft payloads held in the encrypted store, keyed by version_id. */
  drafts?: Record<string, { content_base64: string; sha256: string; size_bytes: number }>;
  /** Additional Work Packs created or joined during this session. */
  extraWorkpacks?: WireWorkpackSummary[];
  directory?: {
    serial: number;
    authority_code: string;
    devices: {
      device_id: string;
      key_id: string;
      person: string | null;
      role: "authority" | "bid_manager" | "department_lead";
      status: "active" | "inactive";
      fingerprint_code: string;
    }[];
  };
  /** Set while this PC holds a recovery kit that is made and not yet in force. */
  waitingKit?: string[];
  /** The code of the kit in force. */
  kitCode?: string;
  /** Set while the Work Pack folder is away, so a change of the kit cannot reach every tender. */
  kitCannotReach?: boolean;
  /** What each tender file that was read here holds, so the same one is not added twice. */
  ingestedTexts?: string[];
  place?: z.input<typeof WorkPackPlace>;
  /** What the folder picker answers: a folder's name, or null when the person cancels. */
  pickedFolder?: string | null;
  /** This PC's licence, what choosing a file leads to, and what the update server offers. */
  licence?: z.input<typeof Licence>;
  pickedLicence?: z.input<typeof Licence> | ErrorCode | null;
  update?: z.input<typeof UpdateOffer> | ErrorCode;
  updateRefusal?: ErrorCode;
  diagnosticLines?: string[];
  heritageWiped?: boolean;
  destroyed?: boolean;
  keyRing?: {
    holders: {
      key_id: string;
      person: string | null;
      role: "authority" | "bid_manager" | "department_lead";
      status: "issued" | "active" | "suspended" | "revoked";
      device_id: string | null;
    }[];
  };
  smsEnabled?: boolean;
  standbyDeviceId?: string | null;
  notificationRoutes?: {
    smtp_host: string | null;
    smtp_port: number | null;
    smtp_user: string | null;
    smtp_from: string | null;
    smtp_password_set: boolean;
    ntfy_url: string | null;
    ntfy_token_set: boolean;
    sms_url: string | null;
    sms_user: string | null;
    sms_password_set: boolean;
    modem_port: string | null;
    sms_order: SmsRouteKind[];
    sms_health: WireSmsHealth;
  };
}

/** A UUIDv7 with a fixed timestamp part, so fixtures stay readable and deterministic. */
const id = (n: number) => `01900000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const hash = (byte: string) => byte.repeat(32);
const ms = (iso: string) => Date.parse(iso);

export const ids = {
  tender: hash("01"),
  org: id(2),
  doc: { itt: id(10), addendum: id(11), annex: id(12) },
  key: {
    authority: id(20),
    bidManager: id(21),
    qaqc: id(22),
    hse: id(23),
    finance: id(24),
    core: id(25),
    legal: id(26),
  },
  section: { qaqc: id(30), hse: id(31), finance: id(32), core: id(33), legal: id(34) },
  req: {
    iso9001: id(40),
    weldingItp: id(41),
    wpsPqr: id(42),
    iso45001: id(43),
    hsePlan: id(44),
    ltiStats: id(45),
    routeSurvey: id(46),
    hydrotest: id(47),
    references: id(48),
    ncdmbPlan: id(49),
    cacCert: id(50),
    taxClearance: id(51),
  },
  suggestion: {
    routeSurvey: id(501),
    weldingExternal: id(502),
    iso45001Stale: id(503),
    ncdmbConf: id(504),
    ltiNoSource: id(505),
    wpsAccepted: id(506),
  },
} as const;

const created = ms("2027-02-02T08:00:00Z");

export const SAMPLE_NOW = ms("2027-02-26T09:00:00Z");

function evidence(n: number, expiresOn: string | null = null) {
  return {
    evidence_id: id(100 + n),
    form: "whole_file" as const,
    content_hash: hash("ab"),
    doc_date: "2026-06-01",
    expires_on: expiresOn,
  };
}

function req(
  reqId: string,
  sectionId: string,
  page: number,
  clause: string,
  quote: string,
  extra: Partial<WireRequirement> = {},
): WireRequirement {
  return {
    req_id: reqId,
    doc_id: ids.doc.itt,
    section_id: sectionId,
    shared_with: [],
    clause_ref: clause,
    page,
    quote,
    kind: "requirement",
    mandatory: true,
    pass_fail: false,
    read_before: [],
    listed_as: null,
    gate_ruling: null,
    counting_ruling: null,
    condition: null,
    weight: 1000,
    confidence: "high",
    status: "assigned",
    override_reason: null,
    evidence: [],
    superseded: null,
    extracted_at: created,
    ...extra,
  };
}

const { req: r, section: s, key: k } = ids;

function requirements(): WireRequirement[] {
  return [
    req(r.iso9001, s.qaqc, 14, "5.1.1", "The bidder shall hold a current ISO 9001 certificate.", {
      weight: 2000,
      status: "met",
      evidence: [evidence(1)],
    }),
    req(r.weldingItp, s.qaqc, 15, "5.1.4", "Submit the inspection and test plan for mainline welding.", {
      status: "partly_met",
      evidence: [evidence(9)],
    }),
    req(r.wpsPqr, s.qaqc, 15, "5.1.5", "Provide qualified WPS and PQR records for API 1104 welding.", {
      status: "met",
      evidence: [evidence(2)],
    }),
    req(r.iso45001, s.hse, 21, "6.2.1", "The bidder shall hold a valid ISO 45001 certificate.", {
      weight: 2000,
      pass_fail: true,
      kind: "returnable_document",
      status: "met",
      evidence: [evidence(3, "2027-01-31")],
    }),
    req(r.hsePlan, s.hse, 22, "6.2.3", "Submit a project HSE plan covering pipeline construction.", {
      status: "met",
      evidence: [evidence(4)],
    }),
    req(r.ltiStats, s.hse, 23, "6.3.2", "State lost-time injury statistics for the last five years.", {
      status: "partly_met",
      evidence: [evidence(10)],
    }),
    req(r.routeSurvey, s.core, 31, "7.1.2", "Describe the route survey and geotechnical method.", {
      weight: 3000,
      status: "met",
      evidence: [evidence(5)],
    }),
    req(r.hydrotest, s.core, 34, "7.4.1", "Submit the hydrostatic test procedure.", {
      status: "met",
      evidence: [evidence(6)],
    }),
    req(r.references, s.core, 36, "7.6.1", "List three completed pipelines of 24 inch or larger.", {
      pass_fail: true,
      status: "met",
      evidence: [evidence(7)],
    }),
    req(r.ncdmbPlan, s.legal, 41, "8.2.1", "Submit a Nigerian Content Plan approved by the regulator.", {
      weight: 2000,
      pass_fail: true,
      kind: "returnable_document",
      status: "not_found",
    }),
    req(r.cacCert, s.legal, 42, "8.3.1", "Provide the certificate of incorporation.", {
      status: "met",
      override_reason: "Certificate sighted by the Authority at the registry.",
    }),
    req(r.taxClearance, s.legal, 42, "8.3.4", "Provide tax clearance certificates for the last three years.", {
      kind: "returnable_document",
    }),
  ];
}

function hasValidEvidence(requirement: WireRequirement, today: string): boolean {
  return requirement.evidence.some((e) => e.expires_on === null || e.expires_on >= today);
}

const UNANSWERED: Partial<Record<RequirementStatus, WireLine["reason"]>> = {
  not_met: "not_met",
  not_found: "not_found",
};

/** The answer counts in full with its document, or when none is needed, and half without it (mirrors `Requirement::score`). */
function scoreAndReason(
  req: WireRequirement,
  needsDocument: boolean,
  today: string,
): Pick<WireLine, "score" | "reason"> {
  const isMet = req.status === "met";
  if (!isMet && req.status !== "partly_met") {
    return { score: "zero", reason: UNANSWERED[req.status] ?? "not_answered_yet" };
  }
  if (isMet && req.override_reason) return { score: "full", reason: "met_by_authority_reason" };
  const isShown = hasValidEvidence(req, today);
  if (req.override_reason || isShown || !needsDocument) {
    if (!isMet) return { score: "half", reason: "partly_met" };
    return { score: "full", reason: isShown ? "met_with_evidence" : "met_without_need_of_evidence" };
  }
  const ranOut = req.evidence.length > 0;
  if (isMet) return { score: "half", reason: ranOut ? "met_but_evidence_expired" : "met_without_evidence" };
  return { score: "quarter", reason: ranOut ? "partly_met_but_evidence_expired" : "partly_met_without_evidence" };
}

function scoreLineFor(req: WireRequirement, today: string): WireLine {
  const { needs_document } = countingOf(req);
  const { score, reason } = scoreAndReason(req, needs_document, today);
  const is_gate = isGate(req);
  return {
    req_id: req.req_id,
    weight: req.weight,
    score,
    reason,
    is_gate,
    needs_document,
    blocks_gate: is_gate && score !== "full",
  };
}

const NO_COUNTS: ItemCounts = {
  answered: 0,
  partly_answered: 0,
  unanswered: 0,
  with_document: 0,
  document_missing: 0,
  not_applicable: 0,
};

function countItems(reqs: WireRequirement[], today: string): ItemCounts {
  const counted = { ...NO_COUNTS };
  for (const req of reqs) {
    const { applies, needs_document } = countingOf(req);
    if (!applies) {
      counted.not_applicable += 1;
      continue;
    }
    counted[req.status === "met" ? "answered" : req.status === "partly_met" ? "partly_answered" : "unanswered"] += 1;
    if (needs_document) counted[hasValidEvidence(req, today) ? "with_document" : "document_missing"] += 1;
  }
  return counted;
}

const addedUp = (all: ItemCounts[]): ItemCounts => {
  const total = { ...NO_COUNTS };
  for (const one of all) for (const key of Object.keys(total) as (keyof ItemCounts)[]) total[key] += one[key];
  return total;
};

interface Tally {
  earned: number;
  possible: number;
}

/** Two points on either side of the least score (mirrors `readiness::CLOSE_CALL_BP`). */
const CLOSE_CALL_BP = 200;

const share = ({ earned, possible }: Tally) => (possible === 0 ? null : Math.floor((earned * 10_000) / possible));

/** Recomputes Compliance Rail readiness across every section (mirrors kotev_readiness::Rail). */
export function recomputeWorldReadiness(world: MemoryWorld): void {
  const { readiness } = world.desk;
  const all: Tally = { earned: 0, possible: 0 };
  const others: Tally = { earned: 0, possible: 0 };
  const scoreOf = (total: Tally, rest: Tally) => {
    const [basis_points, others_basis_points] = [share(total), share(rest)];
    const band = basis_points === null ? null : bandFor(basis_points, others_basis_points, readiness.rule);
    return { basis_points, others_basis_points, band };
  };

  readiness.sections = world.desk.sections.map((sec) => {
    const mine: Tally = { earned: 0, possible: 0 };
    const mineOthers: Tally = { earned: 0, possible: 0 };
    const bound = world.desk.requirements.filter(
      (q) => q.section_id === sec.section_id && q.superseded === null && binds(q),
    );
    const lines = bound
      .filter((q) => counts(q))
      .map((q) => {
        const scored = scoreLineFor(q, world.today);
        for (const tally of isGate(q) ? [all, mine] : [all, mine, others, mineOthers]) {
          tally.possible += scored.weight * QUARTERS.full;
          tally.earned += scored.weight * QUARTERS[scored.score];
        }
        return scored;
      });
    const sectionReadiness: WireSectionReadiness = {
      section_id: sec.section_id,
      ...scoreOf(mine, mineOthers),
      gate_open: lines.filter((l) => l.blocks_gate).length,
      counts: countItems(bound, world.today),
      lines,
    };
    const ws = world.sections[sec.section_id];
    if (ws) {
      ws.section = { ...sec };
      ws.rule = readiness.rule;
      ws.readiness = structuredClone(sectionReadiness);
      ws.requirements = world.desk.requirements.filter(
        (q) => q.section_id === sec.section_id || q.shared_with.includes(sec.section_id),
      );
    }
    return sectionReadiness;
  });

  const openGates = readiness.sections.reduce((sum, sec) => sum + sec.gate_open, 0);
  Object.assign(readiness, scoreOf(all, others));
  readiness.blocked = openGates > 0;
  const live = new Set(world.desk.requirements.filter((q) => q.superseded === null).map((q) => q.req_id));
  readiness.open_doubts = world.desk.doubts.filter((d) => d.settled === null && live.has(d.req_id)).length;
  readiness.open_critical = readiness.sections
    .flatMap((sec) => sec.lines)
    .filter((l) => !l.is_gate && l.score === "zero" && l.weight >= CRITICAL_WEIGHT).length;
  const { basis_points, others_basis_points, band, rule } = readiness;
  Object.assign(readiness, standingOf(readiness, { all: basis_points, others: others_basis_points, band }, rule));
  const deciding = decidingScore(rule, basis_points, others_basis_points).basisPoints;
  readiness.close_call = deciding !== null && Math.abs(deciding - rule.at_least_bp) <= CLOSE_CALL_BP;
  readiness.counts = addedUp(readiness.sections.map((sec) => sec.counts));
  Object.assign(world.finalPolish, {
    blocked: readiness.blocked,
    open_gates: openGates,
    open_doubts: readiness.open_doubts,
    open_critical: readiness.open_critical,
    overall_basis_points: readiness.basis_points,
    others_basis_points: readiness.others_basis_points,
    overall_band: readiness.band,
    ready: readiness.ready,
    good: readiness.good,
    rule: readiness.rule,
  });
}

type Item = WireDesk["missing_items"][number];
type OpenItem = Extract<Item, { status: "open" | "requested" }>;
function missing(n: number, reqId: string, owner: string, brief: string, extra: Partial<OpenItem> = {}): OpenItem {
  return {
    item_id: id(200 + n),
    req_id: reqId,
    brief,
    required_format: null,
    standard_ref: null,
    source_hint: null,
    owner_key_id: owner,
    status: "open",
    ...extra,
  };
}

function keyHolder(keyId: string, person: string, role: Session["role"], department: Session["department"]) {
  return {
    key_id: keyId,
    person,
    role,
    department,
    status: "active" as const,
    device_id: null,
    activated_at: created,
    revoked_at: null,
  };
}

const tender = (): WireDesk["tender"] => ({
  tender_id: ids.tender,
  org_id: ids.org,
  title: "Coastal gas pipeline looping, Lot 3 EPC",
  buyer: "Delta Gas Transmission Ltd",
  reference_no: "DGT/ITT/2027/014",
  jurisdiction: "Nigeria",
  status: "open",
  critical: true,
  confirmed: {
    deadline: { at: ms("2027-03-10T15:00:00Z"), tz: "Africa/Lagos" },
    submission_method: "Sealed hard copy and e-portal upload",
    confirmed_by: k.authority,
    confirmed_at: ms("2027-02-03T10:00:00Z"),
  },
  outcome: null,
  lost_because: null,
  submitted_at: null,
  closed_at: null,
  retention_until: null,
  shredded_at: null,
  key_epoch: 1,
  created_at: created,
});

type Section = WireDesk["sections"][number];
function section(
  sectionId: string,
  department: Section["department"],
  owner: string,
  status: Section["status"],
  versions: Section["versions"] = [],
): Section {
  return { section_id: sectionId, department, owner_key_id: owner, status, versions };
}

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

const SAMPLE_QAQC_V1_ID = hash("71");
const SAMPLE_CORE_V1_ID = hash("72");
const SAMPLE_QAQC_V1_TEXT =
  "QA/QC Section Draft v1 — ISO 9001:2015 Quality Plan & API 1104 Mainline Welding WPS/PQR Schedule.\n" +
  "5.1.5 Our welding procedures for X65 pipe are qualified to API 1104. The register follows.";
const SAMPLE_CORE_V1_TEXT =
  "Core Technical Draft v1 — 24-inch Coastal Pipeline Route Survey, Geotechnical Method, and Hydrotest Procedure.\n" +
  "7.1.2 The corridor is surveyed with RTK-GNSS. The interval of the boreholes is still open.";

export function sampleWorld(): MemoryWorld {
  const reqs = requirements();
  const theTender = tender();
  const docs = sampleDocuments(ids, created);
  const materialByDept = sampleMaterialByDept(ids);
  const allSections: Section[] = [
    section(s.qaqc, "qa_qc", k.qaqc, "published", [
      {
        version_id: SAMPLE_QAQC_V1_ID,
        seq: 1,
        author_key_id: k.qaqc,
        parent_version_id: null,
        created_at: ms("2027-02-20T10:15:00Z"),
      },
    ]),
    section(s.hse, "hse", k.hse, "drafting"),
    section(s.finance, "finance", k.finance, "not_started"),
    section(s.core, "core_technical", k.core, "published", [
      {
        version_id: SAMPLE_CORE_V1_ID,
        seq: 1,
        author_key_id: k.core,
        parent_version_id: null,
        created_at: ms("2027-02-21T14:30:00Z"),
      },
    ]),
    section(s.legal, "legal_hr_national_content", k.legal, "drafting"),
  ];
  const rule = { kind: "others" as const, at_least_bp: 9_000 };
  const desk: WireDesk = {
    tender: theTender,
    readiness: {
      basis_points: null,
      others_basis_points: null,
      band: null,
      blocked: false,
      open_doubts: 0,
      open_critical: 0,
      ready: false,
      good: false,
      close_call: false,
      counts: { ...NO_COUNTS },
      computed_at: ms("2027-02-26T08:55:00Z"),
      rule,
      sections: [],
    },
    rules: { components: [], not_in_tender: [], changes: [], from_last_bid: null },
    sections: allSections,
    requirements: reqs,
    missing_items: [
      missing(1, r.iso45001, k.hse, "Renewed ISO 45001 certificate", {
        status: "requested",
        required_format: "PDF scan of the original",
      }),
      missing(2, r.ncdmbPlan, k.legal, "Nigerian Content Plan with the regulator's approval letter"),
      missing(3, r.ltiStats, k.hse, "Signed LTI statistics for 2022 to 2026"),
      missing(4, r.weldingItp, k.qaqc, "Approved revision of the welding ITP"),
      missing(5, r.taxClearance, k.finance, "Tax clearance certificates 2024 to 2026"),
      {
        ...missing(6, r.hsePlan, k.hse, "HSE plan signed by the HSE manager"),
        status: "resolved",
        resolved_at: ms("2027-02-20T12:00:00Z"),
        evidence: evidence(8),
      },
    ],
    key_holders: [
      keyHolder(k.authority, "Ngozi Eze", "authority", null),
      keyHolder(k.bidManager, "Ibrahim Sule", "bid_manager", null),
      keyHolder(k.qaqc, "Adaeze Nwosu", "department_lead", "qa_qc"),
      keyHolder(k.hse, "Tunde Bakare", "department_lead", "hse"),
      keyHolder(k.finance, "Funmi Adeyemi", "department_lead", "finance"),
      keyHolder(k.core, "Emeka Obi", "department_lead", "core_technical"),
      keyHolder(k.legal, "Zainab Musa", "department_lead", "legal_hr_national_content"),
    ],
    doubts: [],
    release: null,
  };

  const sections: Record<string, WireSection> = {};
  for (const sec of allSections) {
    sections[sec.section_id] = {
      tender: theTender,
      section: sec,
      my_sections: [],
      readiness: {
        section_id: sec.section_id,
        basis_points: null,
        others_basis_points: null,
        band: null,
        gate_open: 0,
        counts: { ...NO_COUNTS },
        lines: [],
      },
      rule,
      requirements: reqs.filter((q) => q.section_id === sec.section_id),
      documents: docs,
      material: materialByDept[sec.department],
      missing_items: [],
      doubts: [],
      recurring: [],
      release: null,
    };
  }

  const world: MemoryWorld = {
    session: {
      key_id: k.authority,
      person: "Ngozi Eze",
      role: "authority",
      department: null,
      time_zone: "Europe/London",
      current_tender_id: ids.tender,
    },
    sync: { last_synced_at: ms("2027-02-26T08:52:00Z"), online: true, last_pass: { ...QUIET_PASS }, unsent: 0 },
    desk,
    sections,
    readinessDetail: sampleReadinessDetail(ids, created),
    finalPolish: sampleFinalPolish(ids, theTender.title, requirements()),
    trace: [],
    claims: [],
    alertsDelivery: sampleAlertsDelivery(ids, theTender.title),
    clockOffsetMinutes: 0,
    notificationSettings: {
      email: null,
      push_endpoint: null,
      sms_number: null,
      time_zone: "Europe/London",
      bid_manager: null,
    },
    pilotMetrics: samplePilotMetrics(),
    heritageFolders: {
      scopes: [
        { scope_id: "scope-epc", display_name: "2024-2026-EPC", rule: "allow", updated_at: created },
        { scope_id: "scope-personal", display_name: "Personal", rule: "exclude", updated_at: created },
      ],
      locked_files: [],
    },
    operations: {
      tender_id: ids.tender,
      tender_title: theTender.title,
      critical: theTender.critical,
      deadline_confirmed: theTender.confirmed !== null,
      disk_encryption: { encrypted: true, method: "LUKS/dm-crypt", enforced: false },
      app_lock: { configured: false, locked: false, timeout_minutes: 15 },
      audit_chain_valid: true,
      audit_records_verified: 42,
      external_send_count: 0,
      in_app_alerts: [
        {
          code: "N-02",
          detail: { kind: "deadline_confirmed", tender_title: theTender.title },
          created_at: ms("2027-02-03T10:00:00Z"),
        },
        {
          code: "N-15",
          detail: { kind: "indexing_finished", files_indexed: 14, files_locked: 0 },
          created_at: ms("2027-02-25T16:10:00Z"),
        },
      ],
      success_log: [
        {
          tender_id: hash("02"),
          title: "Offshore Compressor Station Overhaul, Lot 1",
          outcome: "won",
          score_bps: 9920,
          debrief: "Full technical & HSE score; bid bond verified 72h early.",
          pack_loaded_at: ms("2026-10-20T09:00:00Z"),
          first_draft_at: ms("2026-10-24T11:30:00Z"),
          go_reached_at: ms("2026-11-10T16:00:00Z"),
          approved_at: ms("2026-11-12T10:00:00Z"),
          submitted_at: ms("2026-11-13T14:00:00Z"),
          baseline_hours: 160,
          actual_hours: 34,
          hours_saved: 126,
          hours_delta: 126,
          recorded_at: ms("2026-11-18T14:00:00Z"),
          buyer: "Delta Gas Infrastructure Ltd",
          jurisdiction: "Nigeria",
          contract_value_band: "$50M-$100M",
          currency: "USD",
          loss_reason_code: null,
          addendum_count: 1,
          deadline_revision_count: 0,
          override_count: 0,
          gate_blocks_at_submit: 0,
        },
        ...SAMPLE_PAST.map((past, n) => pastRow(hash(`a${n}`), ms("2026-10-01T09:00:00Z"), past)),
      ],
      retention: { days: 90, ends_at: null, by_itself: true },
    },
    appLockPasscode: null,
    modeB: {
      readiness: "not_in_this_build",
      mode_a_lock: false,
      contract_verified: false,
      provider_name: null,
      base_url: null,
      model: null,
      contract_verified_at: null,
      has_api_key: false,
      external_send_count: 0,
    },
    heritageCorpus: sampleHeritageCorpus(),
    organisationNames: ["Kestrel Marine Ltd"],
    today: "2027-02-26",
    drafts: {
      [SAMPLE_QAQC_V1_ID]: {
        content_base64: utf8ToBase64(SAMPLE_QAQC_V1_TEXT),
        sha256: hash("81"),
        size_bytes: new TextEncoder().encode(SAMPLE_QAQC_V1_TEXT).length,
      },
      [SAMPLE_CORE_V1_ID]: {
        content_base64: utf8ToBase64(SAMPLE_CORE_V1_TEXT),
        sha256: hash("82"),
        size_bytes: new TextEncoder().encode(SAMPLE_CORE_V1_TEXT).length,
      },
    },
    extraWorkpacks: [],
  };
  recomputeWorldReadiness(world);
  traceSample(world);
  return world;
}

/** The HSE department lead's view of the same tender. */
export function leadWorld(): MemoryWorld {
  const world = sampleWorld();
  world.session = {
    key_id: k.hse,
    person: "Tunde Bakare",
    role: "department_lead",
    department: "hse",
    time_zone: "Africa/Lagos",
    current_tender_id: ids.tender,
  };
  return world;
}

export function unenrolledWorld(): MemoryWorld {
  return { ...sampleWorld(), enrolment: { refusal: null } };
}

const thisPc: z.input<typeof ThisPc> = {
  public_keys: JSON.stringify(
    {
      device_id: id(90),
      ed25519_public: "ETqoJkmhKiekw0VHVXeiUGoBGwBFCn+2HlWibNX2uNk=",
      x25519_public: "zVOOjfOPSbPEbGqJinjB+p4rEHSXUpesa4M7MNNEi30=",
    },
    null,
    2,
  ),
  fingerprint_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
};

const NEEDS_ENROLMENT = new Set([
  "session",
  "authority_desk",
  "my_section",
  "open_source",
  "render_source_crop",
  "readiness_detail",
  "final_polish",
  "decide_suggestion",
  "change_trace",
  "draft_suggestion",
  "take_back_suggestion",
  "release_bid",
  "review_release",
  "save_bid_pack",
  "alerts_delivery",
  "notification_settings",
  "save_notification_settings",
  "pilot_metrics",
  "heritage_folders",
  "heritage_search",
  "offered_passages",
  "offer_passage",
  "withdraw_offer",
  "update_requirement_status",
  "attach_evidence",
  "log_missing_item",
  "request_missing_item",
  "waive_missing_item",
  "move_requirement",
  "set_milestone",
  "set_section_publishable",
  "operations_overview",
  "confirm_or_change_deadline",
  "interrogate_tender",
  "export_calendar_ics",
  "export_audit_log",
  "save_heritage_folder",
  "remove_heritage_folder",
  "run_heritage_index",
  "record_outcome",
  "toggle_critical_flag",
  "choose_tender_files",
  "ingest_tender_file",
  "with_authority_visible",
  "set_with_authority_visible",
  "organisation_names",
  "set_organisation_names",
  "draft_win_themes",
  "layout_check",
  "installed_library",
  "install_library_file",
  "check_library_update",
  "search_mail_archive",
  "submission_quality",
  "winning_history",
  "add_past_tender",
  "proven_set",
  "save_proven_set_item",
  "hand_over_proven_set",
  "proven_set_archive",
  "override_requirement",
  "set_bid_rules",
  "rule_on_gate",
  "rule_on_counting",
  "raise_doubt",
  "settle_doubt",
  "allow_reuse",
  "rate_heritage_match",
  "save_blind_pack",
  "read_blind_sheet",
  "import_eval_report",
  "export_analytics_bundle",
  "mode_b_status",
  "configure_mode_b",
  "preview_online_draft",
  "generate_online_draft",
  "list_workpacks",
  "sync_workpack",
  "publish_section_version",
  "download_section_version",
  "create_workpack",
  "section_owners",
  "set_section_owners",
  "join_workpack",
  "recover_keys",
  "next_recovery_kit",
  "change_recovery_kit",
  "rewrite_recovery_grants",
  "take_over_proposal",
  "take_over",
  "rotate_key",
  "hand_over",
  "my_in_app_alerts",
  "request_early_shred",
  "reanchor",
  "directory_view",
  "add_directory_device",
  "mark_directory_inactive",
  "sign_directory",
  "deliver_keys",
  "confirm_repin",
  "wipe_heritage_index",
  "pinned_authority_code",
  "key_ring_view",
  "revoke_key",
  "reassign_key",
  "rename_key",
  "destroy_local_data",
  "sms_enabled",
  "set_sms_enabled",
  "standby_pc",
  "set_standby_pc",
  "notification_routes",
  "save_notification_routes",
  "test_notification_route",
  "check_sms_health",
]);
/** This PC's licence in the sample world, in each state the core can report. */
export function sampleLicence(state: z.input<typeof Licence>["state"]): z.input<typeof Licence> {
  const holds = state === "current" || state === "expires_soon" || state === "expired";
  return {
    state,
    package: holds ? "core" : null,
    expires_at: holds ? Date.UTC(2028, 0, 1) : null,
    activation_code: "KOTEV-7H29-8P4M-9X1Q-4T8N-2B6R-5C3W-1D9J-6F4K-3L7P-8M2S-9V5Z",
  };
}

const refusal = (code: ErrorCode) => ({ code, message: `The core refused: ${code}` });

const SAMPLE_KIT = [
  "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE",
  "FFFFF-GGGGG-HHHHH-JJJJJ-KKKKK",
  "LLLLL-MMMMM-NNNNN-PPPPP-QQQQQ",
] as const;

const SAMPLE_KIT_CODE = "7K3QF";

const kitInForce = (world: MemoryWorld) => ({
  code: world.kitCode ?? "4M9XD",
  every_tender: !world.kitCannotReach,
});

/** Two different shares of the kit that waits, as the core asks for them. */
function checkWaitingKit(world: MemoryWorld, typed: string[]) {
  if (!world.waitingKit) throw refusal("not_found");
  if (typed[0] === typed[1] || !typed.every((share) => world.waitingKit?.includes(share))) {
    throw refusal("code_mismatch");
  }
}

const authorityDevice = (person: string) => ({
  device_id: id(90),
  key_id: ids.key.authority,
  person,
  role: "authority" as const,
  status: "active" as const,
  fingerprint_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
});

const placeOf = (world: MemoryWorld) =>
  world.place ?? { kind: "hosted_api" as const, folder_name: null, reachable: world.sync.online };

function directoryOf(world: MemoryWorld) {
  if (world.directory) return world.directory;
  world.directory = {
    serial: 1,
    authority_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
    devices: [
      {
        device_id: id(90),
        key_id: ids.key.authority,
        person: "Ngozi Eze",
        role: "authority",
        status: "active",
        fingerprint_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
      },
      {
        device_id: id(92),
        key_id: ids.key.hse,
        person: "Tunde Bakare",
        role: "department_lead",
        status: "active",
        fingerprint_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
      },
    ],
  };
  return world.directory;
}

function keyRingOf(world: MemoryWorld) {
  if (world.keyRing) return world.keyRing;
  const listed = directoryOf(world);
  world.keyRing = {
    holders: listed.devices.map((row) => ({
      key_id: row.key_id,
      person: row.person,
      role: row.role,
      status: row.status === "active" ? ("active" as const) : ("issued" as const),
      device_id: row.device_id,
    })),
  };
  return world.keyRing;
}

type SampleKeyRing = NonNullable<MemoryWorld["keyRing"]>;

/** Whether a live key other than `keyId` already goes by this name. */
const holdsName = (ring: SampleKeyRing, person: string, keyId: string) =>
  ring.holders.some((row) => row.key_id !== keyId && row.status !== "revoked" && row.person === person);

function readNewDevice(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const person = typeof args?.person === "string" ? args.person.trim() : "";
  const listedKey = typeof args?.keyId === "string" ? args.keyId : null;
  const role = String(args?.role ?? "");
  if (listedKey === null && person === "") throw refusal("invalid");
  if (listedKey === "" || !args?.publicKeys || String(args.fingerprintCode ?? "").length !== 32) {
    throw refusal("invalid");
  }
  // The signed directory holds one active Authority, the PC that signs it.
  if (role === "authority") throw refusal("directory_refused");
  if (role !== "bid_manager" && role !== "department_lead") throw refusal("invalid");
  return { person, keyId: listedKey ?? id(70 + directoryOf(world).devices.length), role } as const;
}

function handleAddDirectoryDevice(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const { person, keyId, role } = readNewDevice(world, args);
  const ring = keyRingOf(world);
  if (holdsName(ring, person, keyId)) throw refusal("conflict");
  const listed = directoryOf(world);
  const deviceId = id(80 + listed.devices.length);
  for (const row of listed.devices) if (row.key_id === keyId) row.status = "inactive";
  const holder = ring.holders.find((row) => row.key_id === keyId);
  if (holder) Object.assign(holder, { device_id: deviceId, status: "active" });
  else ring.holders.push({ key_id: keyId, person, role, status: "active", device_id: deviceId });
  listed.devices.push({
    device_id: deviceId,
    key_id: keyId,
    person: person || (holder?.person ?? null),
    role,
    status: "active",
    fingerprint_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
  });
  listed.serial += 1;
  return listed;
}

const readKeyAndPerson = (args: Record<string, unknown> | undefined) => ({
  keyId: String(args?.keyId ?? ""),
  person: String(args?.person ?? "").trim(),
});

function handleRenameKey(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const { keyId, person } = readKeyAndPerson(args);
  if (!person) throw refusal("invalid");
  const ring = keyRingOf(world);
  const holder = ring.holders.find((row) => row.key_id === keyId);
  if (!holder) throw refusal("invalid");
  if (holder.status === "revoked") throw refusal("refused");
  if (holdsName(ring, person, keyId)) throw refusal("refused");
  holder.person = person;
  for (const row of directoryOf(world).devices) if (row.key_id === keyId) row.person = person;
  if (world.session.key_id === keyId) world.session = { ...world.session, person };
  return ring;
}

const DEFAULT_SMS_ORDER: SmsRouteKind[] = ["sms_android", "sms_modem", "sms_aggregator"];

function parseSmsOrder(value: unknown, fallback: readonly SmsRouteKind[]): SmsRouteKind[] {
  if (value === null || value === undefined) return [...fallback];
  if (
    !Array.isArray(value) ||
    value.length !== 3 ||
    new Set(value).size !== 3 ||
    !value.every(
      (item): item is SmsRouteKind => item === "sms_android" || item === "sms_modem" || item === "sms_aggregator",
    )
  ) {
    throw refusal("invalid");
  }
  return [...value];
}

function routesOf(world: MemoryWorld) {
  if (world.notificationRoutes) return world.notificationRoutes;
  world.notificationRoutes = {
    smtp_host: null,
    smtp_port: null,
    smtp_user: null,
    smtp_from: null,
    smtp_password_set: false,
    ntfy_url: null,
    ntfy_token_set: false,
    sms_url: null,
    sms_user: null,
    sms_password_set: false,
    modem_port: null,
    sms_order: [...DEFAULT_SMS_ORDER],
    sms_health: {
      checked_at: null,
      android_gateway: "unconfigured",
      modem: "unconfigured",
      modem_signal: null,
    },
  };
  return world.notificationRoutes;
}

function optionalText(value: unknown): string | null {
  return typeof value === "string" && value.trim() ? value.trim() : null;
}

export interface MemoryCore {
  transport: Transport;
  /** Every command the interface sent, in order, so tests can assert what reached the core. */
  calls: { command: string; args: Record<string, unknown> | undefined }[];
}

const DEPARTMENTS: Department[] = ["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"];

function ownSections(world: MemoryWorld): Section[] {
  return world.desk.sections
    .filter((sec) => sec.owner_key_id === world.session.key_id)
    .sort((a, b) => DEPARTMENTS.indexOf(a.department) - DEPARTMENTS.indexOf(b.department));
}

/** The section asked for if the signed-in key owns it, and the first it owns when none is named. */
function ownWorkspace(world: MemoryWorld, asked: unknown = null): WireSection {
  const mine = ownSections(world);
  const section = asked === null ? mine[0] : mine.find((sec) => sec.section_id === asked);
  const ws = section && world.sections[section.section_id];
  if (!ws) throw refusal("not_found");
  const own = new Set(ws.requirements.filter((q) => q.section_id === ws.section.section_id).map((q) => q.req_id));
  ws.missing_items = world.desk.missing_items.filter((item) => own.has(item.req_id));
  const live = new Set(ws.requirements.filter((q) => q.superseded === null).map((q) => q.req_id));
  ws.doubts = world.desk.doubts.filter((d) => d.settled === null && own.has(d.req_id) && live.has(d.req_id));
  ws.recurring = sampleQuality(world.desk).recurring.filter((found) => found.department === ws.section.department);
  ws.my_sections = mine.map(({ section_id, department }) => ({ section_id, department }));
  return ws;
}

function checkTenderId(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (args?.tenderId !== undefined && args.tenderId !== world.desk.tender.tender_id) {
    throw refusal("not_found");
  }
}

function isPublishedSection(sec: Section): boolean {
  return sec.status === "published" || sec.status === "with_authority" || sec.status === "reviewed";
}

function handleOpenSource(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const docId = String(args?.docId ?? "");
  const page = Number(args?.page ?? 1);
  const doc = world.readinessDetail.documents.find((d) => d.doc_id === docId);
  if (!doc) throw refusal("not_found");
  if (doc.pages !== null && page > doc.pages) throw refusal("invalid");
  if (world.session.role === "department_lead") {
    const mine = ownSections(world).flatMap((sec) => ownWorkspace(world, sec.section_id).requirements);
    if (mine.length === 0) throw refusal("not_found");
    if (!mine.some((q) => q.doc_id === docId && q.page === page)) throw refusal("not_allowed");
    return buildSourcePage(doc, page, mine, null);
  }
  // The page keeps its own words, whatever the Authority corrects in the requirements.
  const printed = sampleWorld().desk.requirements.filter((r) => r.doc_id === docId && r.page === page);
  const text = printed.map((r) => `${r.clause_ref ?? ""} ${r.quote}`.trim()).join("\n\n");
  return buildSourcePage(doc, page, world.desk.requirements, text || null);
}

const SAMPLE_CROP_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

async function handleRenderSourceCrop(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  const docId = String(args?.docId ?? "");
  const page = Number(args?.page ?? 1);
  const rawBbox = args?.bbox;
  const maxWidth = args?.maxWidth ?? null;
  if (
    !Array.isArray(rawBbox) ||
    rawBbox.length !== 4 ||
    !rawBbox.every((n) => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 10_000) ||
    rawBbox[0] >= rawBbox[2] ||
    rawBbox[1] >= rawBbox[3] ||
    (maxWidth !== null &&
      (typeof maxWidth !== "number" || !Number.isInteger(maxWidth) || maxWidth < 64 || maxWidth > 1_600))
  ) {
    throw refusal("invalid");
  }
  const doc = world.readinessDetail.documents.find((d) => d.doc_id === docId);
  if (!doc) throw refusal("not_found");
  if (!Number.isInteger(page) || page < 1 || (doc.pages !== null && page > doc.pages)) throw refusal("invalid");
  const bytes = Uint8Array.from(atob(SAMPLE_CROP_PNG_BASE64), (ch) => ch.charCodeAt(0));
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  const sha256 = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
  return {
    doc_id: doc.doc_id,
    page,
    bbox: rawBbox as [number, number, number, number],
    width: 1,
    height: 1,
    sha256,
    png_base64: SAMPLE_CROP_PNG_BASE64,
  };
}

const BEFORE_RELEASE = new Set<string>(["draft", "open", "with_authority"]);
const BEFORE_SUBMISSION = new Set<string>([...BEFORE_RELEASE, "approved"]);

function requireAuthorityBeforeRelease(world: MemoryWorld) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  if (!BEFORE_RELEASE.has(world.finalPolish.tender_status)) throw refusal("refused");
}

/** Whether a requirement has a suggestion that is accepted or can be. */
const hasUsableSuggestion = (world: MemoryWorld, reqId: string) =>
  world.finalPolish.suggestions.some(
    (item) =>
      item.req_id === reqId &&
      [
        "accepted",
        "passed_checks",
        "source_not_ours",
        "source_held_back",
        "offer_held_back",
        "names_other_client",
        "source_gone",
      ].includes(item.state),
  );

/**
 * The files of the offers for a requirement whose passage names another client. The sample model repeats the title of a
 * free one. An offer whose whole file is held back on the PC of the Bid Manager does not reach the Authority.
 */
const heldOffersFor = (world: MemoryWorld, reqId: string) =>
  (world.offers ?? [])
    .filter((one) => {
      const content = world.contentOf?.[one.offer_id];
      return (
        one.req_id === reqId &&
        one.may_prove &&
        !isFileHeld(world, content) &&
        namesOtherClient(world, content, one.passage)
      );
    })
    .map((one) => one.title);

/** What a draft rests on: a passage that a person chose for the requirement, before a record that the search finds. */
function proofFor(world: MemoryWorld, reqId: string) {
  const offer = world.offers?.find(
    (one) => one.req_id === reqId && one.may_prove && !isPassageHeld(world, one.offer_id, one.passage),
  );
  if (offer) {
    const { offer_id: source_ref, title, page, doc_date, passage, by_person } = offer;
    const source = { source_ref, title, page, doc_date, passage, offered_by: by_person };
    return { name: title, stale: false, source };
  }
  for (const m of Object.values(world.sections).flatMap((ws) => ws.material)) {
    if (m.req_id !== reqId || m.origin !== "own_record") continue;
    const { title: name, page, doc_date, stale } = m;
    const passage = `${name}. Approved for use in bids.`;
    const source = { title: `${name}.pdf`, page, doc_date, passage, offered_by: null };
    return { name, stale, source };
  }
  return null;
}

function handleDraftSuggestion(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  requireAuthorityBeforeRelease(world);
  const polish = world.finalPolish;
  if (!polish.local_ai) throw refusal("unavailable");
  const target = world.desk.requirements.find((q) => q.req_id === args?.reqId && isAsked(q));
  if (!target) throw refusal("not_found");
  if (hasUsableSuggestion(world, target.req_id)) throw refusal("refused");
  const held_offers = heldOffersFor(world, target.req_id);
  const gap = (reason: WireDraftGap["reason"], findings: WireDraftGap["findings"] = []) => ({
    polish: polishReply(world),
    outcome: { result: "gap" as const, reason, findings },
    left_out: [],
    held_back: [],
    held_offers,
  });
  const proof = proofFor(world, target.req_id);
  if (proof === null) return gap(held_offers.length > 0 ? "only_held_offers" : "no_matching_files");
  if (proof.stale) return gap("failed_checks", [{ kind: "old_certificate", words: proof.name }]);
  const suggestionId = id(200 + nextSeq());
  polish.suggestions.push({
    suggestion_id: suggestionId,
    req_id: target.req_id,
    clause_ref: target.clause_ref,
    doc_id: target.doc_id,
    page: target.page,
    department: world.desk.sections.find((sec) => sec.section_id === target.section_id)?.department ?? "core_technical",
    round: polish.round,
    anchor: `Clause ${target.clause_ref ?? "unnumbered"}`,
    original_excerpt: target.quote,
    text: `We meet this requirement as recorded in ${proof.name}.`,
    origin: "own_record",
    external_meta: null,
    sources: [
      {
        source_ref: suggestionId,
        doc_id: null,
        stale: false,
        ownership: polish.organisation_named ? "ours" : "unknown",
        ...proof.source,
      },
    ],
    checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
    state: "passed_checks",
    decided: null,
    lost_proof: null,
    refusal_reason: null,
  });
  return {
    polish: polishReply(world),
    outcome: { result: "suggested" as const, suggestion_id: suggestionId },
    left_out: [],
    held_back: [],
    held_offers,
  };
}

/** What the core says of a suggestion that nobody decided on. */
function undecidedState(world: MemoryWorld, item: WireSuggestion): WireSuggestion["state"] {
  const { freshness, confidentiality, consistency, coverage } = item.checks ?? {};
  if (!(freshness && confidentiality && consistency && coverage) || item.sources.length === 0) return "failed_checks";
  return noProof(world, item) ?? "passed_checks";
}

/** Why the text cannot go into the bid now, whatever was decided on it. */
function whyHeld(world: MemoryWorld, item: WireSuggestion): WireSuggestion["lost_proof"] {
  if (clientsIn(world, item.text).length > 0) return "names_other_client";
  // An offer keeps its ID when the same words are offered again from another file.
  const held = item.sources.filter(({ offered_by, source_ref, passage }) =>
    isPassageHeld(world, offered_by === null ? item.suggestion_id : source_ref, passage),
  );
  if (held.length === 0) return null;
  return held.some((source) => source.offered_by === null) ? "source_held_back" : "offer_held_back";
}

function noProof(world: MemoryWorld, item: WireSuggestion): WireSuggestion["lost_proof"] {
  const held = whyHeld(world, item);
  if (held === "names_other_client") return held;
  const comesFrom = (ownership: string) => item.sources.some((source) => source.ownership === ownership);
  if (comesFrom("not_ours")) return "source_not_ours";
  // An offered passage comes from no file on this PC, so it outlasts the index.
  const hasLeft = world.heritageWiped && item.sources.some((source) => source.offered_by === null);
  const isGone = world.finalPolish.organisation_named || hasLeft;
  return held ?? (isGone && comesFrom("unknown") ? "source_gone" : null);
}

/** Says anew whose documents the sources are. `toldFrom` gives the label of a source that has one. */
function relabelSources(world: MemoryWorld, toldFrom: (ownership: string) => "ours" | "not_ours" | "unknown") {
  for (const item of world.finalPolish.suggestions) {
    item.sources = item.sources.map((source) => ({
      ...source,
      ownership: source.ownership && toldFrom(source.ownership),
    }));
    restate(world, item);
  }
}

/** Works out again whether an undecided suggestion can be accepted, and what became of the sources of an accepted one. */
function restate(world: MemoryWorld, item: WireSuggestion) {
  item.lost_proof = item.state === "accepted" ? (whyHeld(world, item) ?? noProof(world, item)) : null;
  const isOver = item.state === "clause_replaced" || item.state === "found_wrong";
  if (item.decided === null && !isOver) item.state = undecidedState(world, item);
}

function handleTakeBackSuggestion(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  requireAuthorityBeforeRelease(world);
  const item = world.finalPolish.suggestions.find((sg) => sg.suggestion_id === args?.suggestionId);
  if (!item) throw refusal("not_found");
  if (item.decided === null || !clauseStands(world, item.req_id)) throw refusal("refused");
  if (item.state === "rejected" && hasUsableSuggestion(world, item.req_id)) throw refusal("refused");
  item.decided = null;
  item.lost_proof = null;
  item.state = undecidedState(world, item);
  recordChange(world, { reqId: item.req_id, what: decidedText(item, "taken_back"), reason: null, at: SAMPLE_NOW });
  return polishReply(world);
}

function handleDecideSuggestion(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  requireAuthorityBeforeRelease(world);
  const suggestionId = String(args?.suggestionId ?? "");
  const accepted = Boolean(args?.accepted);
  const item = world.finalPolish.suggestions.find((sg) => sg.suggestion_id === suggestionId);
  if (!item) throw refusal("not_found");
  const isOver = item.decided !== null || item.state === "released" || item.state === "found_wrong";
  if (isOver || !clauseStands(world, item.req_id)) throw refusal("refused");
  if (accepted) {
    if (undecidedState(world, item) !== "passed_checks") throw refusal("refused");
  }
  const reason = String(args?.reason ?? "").trim() || null;
  if (accepted && reason === null) throw refusal("invalid");
  item.state = accepted ? "accepted" : "rejected";
  item.decided = { accepted, by_person: world.session.person, at: SAMPLE_NOW, reason };
  recordChange(world, { reqId: item.req_id, what: decidedText(item, item.state), reason, at: SAMPLE_NOW });
  return polishReply(world);
}

const sampleApproval = (round: number) => id(900 + round);

/** The letters that Unicode does not take apart, as `kotev_domain::names::fold` writes them. */
const PLAIN_LETTERS: Record<string, string> = {
  ø: "o",
  đ: "d",
  ð: "d",
  ħ: "h",
  ı: "i",
  ł: "l",
  ŧ: "t",
  æ: "ae",
  œ: "oe",
  ß: "ss",
};

const plainText = (text: string) =>
  text
    .replace(/[™℠]/g, " ")
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[øđðħıłŧæœß]/g, (letter) => PLAIN_LETTERS[letter] ?? letter);

/** The words of a plain text that names are compared on. What a French word leaves before an apostrophe keeps it: "d'". */
const everyWord = (plain: string) =>
  plain.replace(/[\u2018\u2019\u02bc]/g, "'").match(/(?<![\p{L}\d])(?:[cdjlmnst]|qu)'(?=[\p{L}\d])|[\p{L}\d]+/gu) ?? [];

/** Words that say nothing in a name. */
const IGNORED = new Set(["and", "et", "of", "the"]);

const wordsAsWritten = (plain: string) => everyWord(plain).filter((word) => !IGNORED.has(word));

const nameWords = (plain: string) => wordsAsWritten(plain).map((word) => word.replace("'", ""));

/** The words of a text that is searched for names. Before a capital an elision is part of a name: "L'Oréal". */
const textWords = (text: string) => wordsAsWritten(plainText(text.replace(/['\u2018\u2019\u02bc](?=\p{Lu})/gu, " ")));

/** The endings that `kotev_domain::names` leaves out of a name. */
const LEGAL_ENDINGS = new Set(
  (
    "ltd limited plc inc incorporated llc llp lp corp corporation co company gmbh ag sa nv bv spa srl sarl sas pty pte " +
    "bhd sdn nig eurl sasu snc cie"
  ).split(" "),
);

/** What the core matches a name on: no accents, no "and", no legal ending. Null when that says nothing. */
function nameKey(name: string): string | null {
  const plain = plainText(name);
  const key = nameWords(plain.replace(/(?<=(?<!\p{L})\p{L})\.(?=\p{L})/gu, ""));
  while (key.length > 1 && LEGAL_ENDINGS.has(key.at(-1) ?? "")) key.pop();
  const joined = key.join("");
  const letters = joined.match(/\p{L}/gu)?.length ?? 0;
  if (letters < 2 || [...name].length > 120 || key.every((word) => LEGAL_ENDINGS.has(word))) return null;
  // "Davis" and "D'Avis" are two names.
  return /['\u2018\u2019\u02bc]/.test(plain) ? `${joined}'` : joined;
}

/** Whether two names stand for one organisation: "Okpai Power Ltd" and "Okpai Power". */
const sameName = (a: string, b: string) => nameKey(a)?.replace("'", "") === nameKey(b)?.replace("'", "");

/** Whether a text of these words says the name, in whole words that can be joined or apart. "d'avis" is not "Davis". */
function saysName(words: readonly string[], name: string): boolean {
  const key = nameKey(name);
  if (key === null) return false;
  return words.some((first, start) => {
    let left = key.replace("'", "");
    let end = start;
    for (; end < words.length && left !== ""; end += 1) {
      const word = (words[end] ?? "").replace("'", "");
      if (!left.startsWith(word)) return false;
      left = left.slice(word.length);
    }
    return left === "" && (key.endsWith("'") || !first.endsWith("'"));
  });
}

/** Small words that an abbreviation can leave out, as `kotev_domain::names` has them. */
const PARTICLES = new Set("a au aux de des du en for in la le les on pour".split(" "));

/** Whether these letters are the first ones of the words, with or without the small words and the legal ending. */
function areInitials(letters: string, words: readonly string[]): boolean {
  const [word, ...rest] = words;
  if (word === undefined) return letters === "";
  if (letters.startsWith(word.charAt(0)) && areInitials(letters.slice(1), rest)) return true;
  const isSmall = word.endsWith("'") || [IGNORED, PARTICLES, LEGAL_ENDINGS].some((small) => small.has(word));
  return isSmall && areInitials(letters, rest);
}

function isShortFor(short: string, name: string): boolean {
  const letters = nameKey(short)?.replace("'", "") ?? "";
  const words = everyWord(plainText(name));
  return letters.length > 1 && words.length <= 16 && areInitials(letters, words);
}

/** The other clients that a text names. The buyer of the tender and its short forms are not looked for. */
function clientsIn(world: MemoryWorld, text: string): string[] {
  const buyer = world.desk.tender.buyer ?? "";
  const buyerWords = nameWords(plainText(buyer));
  const isBuyer = (name: string) => saysName(buyerWords, name) || isShortFor(name, buyer) || isShortFor(buyer, name);
  const words = textWords(text);
  const entered = world.clientNames ?? [];
  // "Loreal" and "L'Oréal" can both be on the list, and every text has the first of them.
  const named = entered.filter((name) => !isBuyer(name) && saysName(words, name));
  return [...new Set(named.map((name) => entered.find((one) => sameName(one, name)) ?? name))];
}

const bothLists = (world: MemoryWorld) => ({ names: world.organisationNames, clients: world.clientNames ?? [] });

/** Each name once, by what it is compared on. */
function enteredNames(entered: unknown, most: number): Map<string, string> {
  const byKey = new Map<string, string>();
  for (const name of Array.isArray(entered) ? entered.map((one) => String(one).trim()) : []) {
    if (name === "") continue;
    const key = nameKey(name);
    if (key === null) throw refusal("invalid");
    if (!byKey.has(key)) byKey.set(key, name);
  }
  if (byKey.size > most) throw refusal("invalid");
  return byKey;
}

function handleSetOrganisationNames(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const own = enteredNames(args?.names, 20);
  const clients = enteredNames(args?.clients, 100);
  // "Loreal" is the organisation too when it goes by "L'Oréal".
  const same = new Set([...own.keys()].map((key) => key.replace("'", "")));
  if ([...clients.keys()].some((key) => same.has(key.replace("'", "")))) throw refusal("invalid");
  world.clientNames = [...clients.values()];
  const names = [...own.values()];
  const wasNamed = world.organisationNames.length > 0;
  world.organisationNames = names;
  world.finalPolish.organisation_named = names.length > 0;
  if (names.length === 0) relabelSources(world, () => "unknown");
  // The files of the sample world are the organisation's own.
  else if (!(wasNamed || world.heritageWiped)) relabelSources(world, () => "ours");
  warnAgain(world);
  return bothLists(world);
}

function handleAllowReuse(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const same = Object.values(world.heritageCorpus)
    .flat()
    .filter((hit) => hit.content_hash === args?.contentHash);
  const content = same[0]?.content_hash;
  if (content === undefined) throw refusal("not_found");
  const had = world.reuseAllowed?.[content] ?? { flags: [], clients: [] };
  const [flags, clients] = [args?.flags as typeof had.flags, args?.clients as string[]];
  const allowed =
    args?.isAllowed === true
      ? { flags: [...new Set([...had.flags, ...flags])], clients: [...new Set([...had.clients, ...clients])] }
      : { flags: [], clients: [] };
  world.reuseAllowed = { ...world.reuseAllowed, [content]: allowed };
  warnAgain(world);
  return { content_hash: content, allowed };
}

/** Works out which passages are held back, and what that means for the suggestions that rest on them. */
function warnAgain(world: MemoryWorld) {
  for (const hit of Object.values(world.heritageCorpus).flat()) {
    const allowed = world.reuseAllowed?.[hit.content_hash] ?? { flags: [], clients: [] };
    if (world.clientNames) {
      // One that a person was told of keeps the spelling of that day.
      hit.other_clients = clientsIn(world, hit.excerpt).map(
        (name) => allowed.clients.find((had) => sameName(had, name)) ?? name,
      );
    }
    hit.is_file_held = hit.flags.some((flag) => !allowed.flags.includes(flag));
    hit.is_held = hit.is_file_held || hit.other_clients.some((client) => !allowed.clients.includes(client));
  }
  for (const item of world.finalPolish.suggestions) restate(world, item);
}

const isHeld = (world: MemoryWorld, isIt: (hit: WireHeritageHit) => boolean) =>
  Object.values(world.heritageCorpus)
    .flat()
    .some((hit) => isIt(hit) && hit.is_held);

const isFileHeld = (world: MemoryWorld, content: string | undefined) =>
  isHeld(world, (hit) => hit.content_hash === content && hit.is_file_held);

/**
 * Whether these words of a file name a client that nobody allowed for it. The words were kept, and a search of today can
 * show others of the same file.
 */
function namesOtherClient(world: MemoryWorld, content: string | undefined, passage: string | null): boolean {
  if (content === undefined) return false;
  const told = world.reuseAllowed?.[content]?.clients ?? [];
  const isNew = (name: string) => !told.some((had) => sameName(had, name));
  const isShownAsHeld = (hit: WireHeritageHit) =>
    hit.content_hash === content && hit.excerpt === passage && !hit.is_file_held;
  return clientsIn(world, passage ?? "").some(isNew) || isHeld(world, isShownAsHeld);
}

/** Whether the passage behind an offer or a suggestion is held back, or its whole file. Another file can hold the same words. */
function isPassageHeld(world: MemoryWorld, itemId: string, passage: string | null): boolean {
  const content = world.contentOf?.[itemId];
  return isFileHeld(world, content) || namesOtherClient(world, content, passage);
}

/** Puts out the next round on every PC of the sample world. */
export function releaseSampleBid(world: MemoryWorld, releasedAt = SAMPLE_NOW) {
  const { round } = world.finalPolish;
  const release = { round, released_at: releasedAt };
  world.desk.tender.status = "approved";
  world.desk.release = {
    ...release,
    sections: world.desk.sections.map(({ section_id, department }) => ({
      section_id,
      department,
      review: null,
      new_draft: false,
    })),
  };
  traceRelease(world, releasedAt);
  for (const ws of Object.values(world.sections)) {
    ws.tender.status = "approved";
    const before = ws.release?.insertions ?? [];
    const insertions = insertionsOf(world, ws.section.department);
    ws.release = {
      ...release,
      approval_id: sampleApproval(round),
      change_count: inTheBid(world).length,
      insertions,
      left_out: before.filter(
        (gone) => !insertions.some((kept) => kept.text === gone.text && kept.clause_ref === gone.clause_ref),
      ),
      review: null,
    };
  }
  world.finalPolish.tender_status = "approved";
}

function handleReviewRelease(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const ws = ownWorkspace(world, args?.sectionId);
  const answer = world.desk.release?.sections.find((s) => s.section_id === ws.section.section_id);
  if (!ws.release || !answer || ws.release.approval_id !== args?.approvalId) throw refusal("not_found");
  if (world.desk.tender.status !== "approved") throw refusal("refused");
  const review = args?.accepted === true ? "accepted" : "corrected";
  ws.release.review = review;
  answer.review = review;
  if (review === "accepted") {
    ws.section.status = "reviewed";
    return ws;
  }
  openAgain(world);
  return ws;
}

/** A released bid goes back to work, and the next round starts with the texts of this one. */
function openAgain(world: MemoryWorld) {
  for (const other of Object.values(world.sections)) other.tender.status = "open";
  world.desk.tender.status = "open";
  world.finalPolish.tender_status = "open";
  world.finalPolish.round += 1;
  world.finalPolish.bid_pack = null;
  for (const item of world.finalPolish.suggestions) if (item.state === "released") item.state = "accepted";
}

/** What a clause says now, and what it said before somebody corrected it. */
const wordsOf = (req: WireRequirement): string[] => [req.quote, ...req.read_before];

/** Holds every live requirement against the list of the Authority. */
function applyComponents(world: MemoryWorld): void {
  const { rules, requirements } = world.desk;
  const live = requirements.filter((req) => req.superseded === null);
  for (const req of live) {
    // Better words for the same clause take no gate away.
    const named = wordsOf(req).flatMap((words) => rules.components.filter((entered) => names(words, entered)))[0];
    changeGate(req, { listed_as: named === undefined ? null : componentName(named) });
  }
  rules.not_in_tender = rules.components
    .filter((entered) => !live.some((req) => wordsOf(req).some((words) => names(words, entered))))
    .map(componentName);
  world.finalPolish.not_in_tender = rules.not_in_tender;
}

function handleSetBidRules(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const { desk, session } = world;
  if (session.role !== "authority") throw refusal("not_allowed");
  const components = readComponents((args?.components ?? []) as string[]);
  const least = Number(args?.leastBp);
  if (components === null || !Number.isInteger(least) || least < 7_000 || least > 10_000) throw refusal("invalid");
  const release = { kind: args?.rule === "others" ? ("others" as const) : ("overall" as const), at_least_bp: least };
  const saved = JSON.stringify([desk.readiness.rule.kind, desk.readiness.rule.at_least_bp, desk.rules.components]);
  // The same rules again are no change.
  if (desk.rules.changes.length > 0 && saved === JSON.stringify([release.kind, least, components])) return desk;
  if (!BEFORE_RELEASE.has(desk.tender.status)) throw refusal("refused");
  desk.readiness.rule = release;
  desk.rules.components = components;
  desk.rules.from_last_bid = null;
  desk.rules.changes.push({ rules: { release, components }, changed_by: session.key_id, changed_at: SAMPLE_NOW });
  applyComponents(world);
  recomputeWorldReadiness(world);
  return desk;
}

/** A requirement and every later wording of its clause, the oldest first. */
function wordingsFrom(world: MemoryWorld, reqId: string): MemoryWorld["desk"]["requirements"] {
  const wordings: MemoryWorld["desk"]["requirements"] = [];
  for (let next: string | null = reqId; next !== null; ) {
    const req = world.desk.requirements.find((q) => q.req_id === next);
    if (!req) break;
    wordings.push(req);
    next = req.superseded === null || typeof req.superseded === "string" ? null : req.superseded.replaced_by;
  }
  return wordings;
}

/** Whether the Authority eased the clause, or somebody ruled on one of its wordings before. */
const isDecided = (target: WireRequirement, wordings: WireRequirement[]): boolean =>
  isEasedByAuthority(target) || wordings.some((req) => req.gate_ruling !== null);

/** New words of a clause, and a clause that turns into a gate, keep its importance. The rest somebody has to say again. */
function keepImportance(req: WireRequirement) {
  const ruling = req.counting_ruling;
  if (!ruling) return;
  const counting = countingAsRead(req, ruling.counting.importance);
  req.counting_ruling = { ...ruling, counting, importance_only: true };
}

/** Changes what makes a clause a mandatory gate. */
function changeGate(req: WireRequirement, change: Partial<Pick<WireRequirement, "listed_as" | "gate_ruling">>) {
  const wasGate = isGate(req);
  Object.assign(req, change);
  if (!wasGate && isGate(req)) keepImportance(req);
}

function handleRuleOnGate(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const { desk, session } = world;
  const isGateNow = args?.isGate === true;
  const reason = String(args?.reason ?? "").trim();
  if (session.role === "department_lead" || (session.role === "bid_manager" && !isGateNow))
    throw refusal("not_allowed");
  if (!reason) throw refusal("invalid");
  if (!(isGateNow ? BEFORE_SUBMISSION : BEFORE_RELEASE).has(desk.tender.status)) throw refusal("refused");
  const wordings = wordingsFrom(world, String(args?.reqId));
  // A new gate goes on to the latest words of its clause.
  const target = isGateNow ? wordings.at(-1) : wordings[0];
  if (!target) throw refusal("not_found");
  if (target.superseded !== null) throw refusal("refused");
  if (session.role === "bid_manager" && isDecided(target, wordings)) throw refusal("not_allowed");
  const what = { kind: "gate_set" as const, was_gate: isGate(target), is_gate: isGateNow };
  changeGate(target, {
    gate_ruling: { is_gate: isGateNow, reason, ruled_by: session.key_id, ruled_at: SAMPLE_NOW },
  });
  // The Authority can say once more that it is a gate, and the later word stands.
  if (isGateNow && session.role === "authority") keepImportance(target);
  recordChange(world, { reqId: target.req_id, what, reason, at: SAMPLE_NOW });
  recomputeWorldReadiness(world);
  return desk;
}

const WEIGHTS = { normal: 1_000, important: 2_000, critical: 3_000 } as const;

/**
 * What a word on old words says of the new ones: the importance alone. What somebody said of the new words stands, but
 * the Authority does not take over what a Bid Manager said.
 */
function lateCounting(target: WireRequirement, importance: Counting["importance"], isAuthority: boolean) {
  const ruling = target.counting_ruling;
  const stands = ruling !== null && !ruling.importance_only && (ruling.by_authority || !isAuthority);
  const counting = stands ? { ...countingOf(target), importance } : countingAsRead(target, importance);
  return { counting, importance_only: !stands };
}

function handleRuleOnCounting(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const { desk, session } = world;
  const reason = String(args?.reason ?? "").trim();
  if (session.role === "department_lead") throw refusal("not_allowed");
  if (!reason) throw refusal("invalid");
  if (!BEFORE_RELEASE.has(desk.tender.status)) throw refusal("refused");
  const wordings = wordingsFrom(world, String(args?.reqId));
  const target = wordings.at(-1);
  if (!target) throw refusal("not_found");
  if (target.superseded !== null) throw refusal("refused");
  const isAuthority = session.role === "authority";
  const was = countingOf(target);
  const said = args?.counting as Counting;
  const { counting, importance_only } =
    wordings.length === 1
      ? { counting: { ...said }, importance_only: false }
      : lateCounting(target, said.importance, isAuthority);
  const easesGate =
    isGate(target) && ((was.applies && !counting.applies) || (was.needs_document && !counting.needs_document));
  const isSettled = target.counting_ruling?.by_authority || target.override_reason !== null;
  if (!isAuthority && (easesGate || isSettled)) throw refusal("not_allowed");
  target.weight = WEIGHTS[counting.importance];
  target.counting_ruling = {
    counting,
    reason,
    ruled_by: session.key_id,
    by_authority: isAuthority,
    importance_only,
    ruled_at: SAMPLE_NOW,
  };
  const what = { kind: "counting_set" as const, from: was, to: countingOf(target) };
  recordChange(world, { reqId: target.req_id, what, reason, at: SAMPLE_NOW });
  recomputeWorldReadiness(world);
  return desk;
}

type WireDoubt = WireDesk["doubts"][number];

const acceptedAtOf = ({ about }: WireDoubt) => (about === "reading" ? null : about.inserted_text.accepted_at);

function handleRaiseDoubt(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const { desk, session, finalPolish } = world;
  if (session.role === "department_lead") throw refusal("not_allowed");
  const target = desk.requirements.find((q) => q.req_id === args?.reqId);
  const acceptedAt = (args?.acceptedAt ?? null) as number | null;
  const isReleased = finalPolish.suggestions.some(
    (item) => item.state === "released" && item.req_id === target?.req_id && item.decided?.at === acceptedAt,
  );
  if (!target || (acceptedAt !== null && !isReleased)) throw refusal("not_found");
  const note = String(args?.note ?? "").trim();
  if (!note) throw refusal("invalid");
  if (target.superseded !== null || !BEFORE_SUBMISSION.has(desk.tender.status)) throw refusal("refused");
  desk.doubts.push({
    doubt_id: id(850 + nextSeq()),
    req_id: target.req_id,
    about: acceptedAt === null ? "reading" : { inserted_text: { accepted_at: acceptedAt } },
    kind: args?.kind as WireDoubt["kind"],
    note,
    raised_by: session.key_id,
    raised_at: SAMPLE_NOW,
    settled: null,
  });
  recomputeWorldReadiness(world);
  return desk;
}

/** What the Authority found about a requirement as it was read: other words, or none at all. */
function changeReading(
  world: MemoryWorld,
  old: WireRequirement,
  corrected: { req_id: string; quote: string; binding: Binding } | null,
  reason: string,
) {
  const what = corrected
    ? { kind: "reading_corrected" as const, to: corrected.quote, was: readAs(old), binding: corrected.binding }
    : { kind: "reading_struck" as const };
  recordChange(world, { reqId: old.req_id, what, reason, at: SAMPLE_NOW });
  old.superseded = corrected ? { replaced_by: corrected.req_id } : "struck";
  if (corrected) {
    const reread: WireRequirement = {
      ...old,
      req_id: corrected.req_id,
      quote: corrected.quote,
      mandatory: corrected.binding !== "optional",
      pass_fail: corrected.binding === "gate",
      read_before: [...old.read_before, old.quote],
      gate_ruling: old.gate_ruling?.is_gate ? old.gate_ruling : null,
      confidence: "high",
      status: "assigned",
      override_reason: null,
      evidence: [],
      superseded: null,
      extracted_at: SAMPLE_NOW,
    };
    keepImportance(reread);
    world.desk.requirements.push(reread);
    // One finding does not answer the other flags on the clause.
    for (const doubt of world.desk.doubts) {
      const isOther = doubt.settled === null && doubt.about === "reading" && doubt.req_id === old.req_id;
      if (isOther) doubt.req_id = corrected.req_id;
    }
  }
  applyComponents(world);
}

/** The words and how binding they are, which belong together. */
function correctionIn(args: Record<string, unknown> | undefined) {
  const quote = String(args?.quote ?? "").trim();
  const binding = (args?.binding ?? null) as Binding | null;
  return quote.length > 0 && binding !== null ? { quote, binding } : null;
}

/** Who may settle a doubt, and with what. The Authority alone finds; whoever raised it can take it back. */
function checkedFinding(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const { desk, session } = world;
  const doubt = desk.doubts.find((d) => d.doubt_id === args?.doubtId);
  const outcome = args?.outcome as "stands" | "corrected" | "struck";
  const isTakenBack = session.role === "bid_manager" && outcome === "stands" && doubt?.raised_by === session.key_id;
  if (session.role !== "authority" && !isTakenBack) throw refusal("not_allowed");
  const target = desk.requirements.find((q) => q.req_id === doubt?.req_id);
  if (!doubt || !target) throw refusal("not_found");
  const reason = String(args?.reason ?? "").trim();
  const corrected = correctionIn(args);
  if (!reason || (outcome === "corrected") !== (corrected !== null)) throw refusal("invalid");
  const isOpen = doubt.settled === null && BEFORE_SUBMISSION.has(desk.tender.status);
  if (!isOpen || (acceptedAtOf(doubt) !== null && outcome === "corrected")) throw refusal("refused");
  return { doubt, target, outcome, corrected, reason };
}

/** The next release goes without the text that was accepted at this moment. */
function leaveTextOut(world: MemoryWorld, acceptedAt: number, reason: string) {
  const wrong = world.finalPolish.suggestions.find((item) => item.decided?.at === acceptedAt);
  if (!wrong) return;
  wrong.decided = null;
  wrong.state = "found_wrong";
  recordChange(world, { reqId: wrong.req_id, what: decidedText(wrong, "taken_back"), reason, at: SAMPLE_NOW });
}

/** The entry that these arguments replace, and none for a new one. */
function entryToCorrect(log: MemoryWorld["operations"]["success_log"], corrects: unknown, title: string) {
  const known = log.find((row) => row.pack_loaded_at === null && row.tender_id === corrects);
  if (corrects && !known) throw refusal("not_found");
  if (log.some((row) => row !== known && row.title.toLowerCase() === title.toLowerCase())) {
    throw refusal("conflict");
  }
  return known;
}

function handleAddPastTender(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const title = String(args?.title ?? "").trim();
  const outcome = args?.outcome;
  if (title === "" || (outcome !== "won" && outcome !== "lost")) throw refusal("invalid");
  const log = world.operations.success_log;
  const known = entryToCorrect(log, args?.corrects, title);
  const row = pastRow(known?.tender_id ?? hash(`b${log.length % 10}`), SAMPLE_NOW, {
    title,
    outcome,
    buyer: (args?.buyer ?? null) as string | null,
    value: (args?.contractValueBand ?? null) as string | null,
    reason: outcome === "lost" ? ((args?.lostBecause ?? null) as LossReason | null) : null,
    debrief: String(args?.debrief ?? ""),
  });
  world.operations.success_log = [row, ...log.filter((other) => other !== known)];
  return null;
}

function handleSettleDoubt(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const { doubt, target, outcome, corrected: found, reason } = checkedFinding(world, args);
  const acceptedAt = acceptedAtOf(doubt);
  const corrected = found && { req_id: id(870 + nextSeq()), ...found };
  doubt.settled = {
    outcome: corrected ? { kind: "corrected", ...corrected } : { kind: outcome === "struck" ? "struck" : "stands" },
    reason,
    settled_by: world.session.key_id,
    settled_at: SAMPLE_NOW,
  };
  if (outcome !== "stands") {
    if (world.desk.tender.status === "approved") openAgain(world);
    if (acceptedAt === null) changeReading(world, target, corrected, reason);
    else leaveTextOut(world, acceptedAt, reason);
  }
  recomputeWorldReadiness(world);
  return world.desk;
}

function handleReleaseBid(world: MemoryWorld) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const isUnexplained = (item: MemoryWorld["finalPolish"]["suggestions"][number]) =>
    item.state === "accepted" && !item.decided?.reason;
  if (!world.finalPolish.ready || inTheBid(world).some(isUnexplained)) throw refusal("refused");
  if (inTheBid(world).some((item) => whyHeld(world, item) !== null)) throw refusal("held_back");
  releaseSampleBid(world);
  world.finalPolish.bid_pack = {
    file_name: `${world.finalPolish.tender_title} - round ${world.finalPolish.round}.zip`,
    size_bytes: 1_843_200,
    section_files: 2,
    released_at: SAMPLE_NOW,
  };
  for (const item of inTheBid(world)) {
    item.state = "released";
    item.lost_proof = null;
  }
  return polishReply(world);
}

function handleHeritageSearch(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const rawQuery = String(args?.query ?? "").trim();
  // The search covers what the PC of this person has indexed. Those who run the bid need no section for it.
  const indexed =
    world.session.role === "department_lead"
      ? ownSections(world).map((sec) => world.heritageCorpus[sec.department] ?? [])
      : Object.values(world.heritageCorpus);
  const searched = world.heritageFolders.scopes.some((scope) => scope.rule === "allow");
  const corpus = world.heritageWiped || !searched ? [] : indexed.flat();
  const terms = rawQuery
    .toLowerCase()
    .split(/\s+/)
    .filter((t) => t.length > 0);
  const found =
    terms.length === 0
      ? corpus
      : corpus.filter((hit) => {
          const hay = `${hit.title} ${hit.excerpt}`.toLowerCase();
          return terms.some((term) => hay.includes(term));
        });
  const named = world.organisationNames.length > 0;
  const hits = named ? found : found.map((hit) => ({ ...hit, ownership: "unknown" as const }));
  const library = libraryPassages(world.library, terms);
  return { engine: "bge-m3 (1,024-dim cosine) + SQLite FTS5 RRF", query: rawQuery, hits, library };
}

function offersReply(world: MemoryWorld): z.input<typeof OfferedPassages> {
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  const status = world.finalPolish.tender_status;
  const over = status === "closed" ? ("closed" as const) : ("released" as const);
  return {
    closed: BEFORE_RELEASE.has(status) ? null : over,
    unsent: world.offersUnsent ?? false,
    // Each goes on to the new words of its clause.
    offers: (world.offers ?? []).flatMap((offer) => {
      const content = world.contentOf?.[offer.offer_id];
      const isTheirFileHeld = isFileHeld(world, content);
      const isAuthority = world.session.role === "authority";
      if (isTheirFileHeld && isAuthority) return [];
      const why = isAuthority ? ("names_client" as const) : ("held_here" as const);
      const withheld = isTheirFileHeld || namesOtherClient(world, content, offer.passage) ? why : null;
      const clause = wordingsFrom(world, offer.req_id).at(-1);
      if (!clause) return { ...offer, withheld, stands: false };
      const { req_id, clause_ref, page, quote } = clause;
      return { ...offer, withheld, req_id, clause_ref, clause_page: page, quote, stands: isAsked(clause) };
    }),
  };
}

function handleOfferPassage(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  if (world.session.role !== "bid_manager") throw refusal("not_allowed");
  const { closed, offers } = offersReply(world);
  if (closed !== null) throw refusal("refused");
  const clause = world.desk.requirements.find((q) => q.req_id === args?.reqId && isAsked(q));
  const hit = Object.values(world.heritageCorpus)
    .flat()
    .find((one) => one.content_hash === args?.contentHash && one.passage_hash === args?.passageHash);
  if (!clause || !hit) throw refusal("not_found");
  const ownership = world.organisationNames.length > 0 ? hit.ownership : "unknown";
  if (ownership === "not_ours") throw refusal("refused");
  if (hit.is_held) throw refusal("held_back");
  const note = (args?.note ?? null) as string | null;
  const isSame = (had: (typeof offers)[number]) => had.req_id === clause.req_id && had.passage === hit.excerpt;
  const had = offers.find(isSame);
  const offerId = (had ?? world.withdrawnOffers?.find(isSame))?.offer_id ?? id(1200 + nextSeq());
  world.contentOf = { ...world.contentOf, [offerId]: hit.content_hash };
  if (had) {
    const { title, page, doc_date } = hit;
    const better = { title, page, doc_date, ownership, may_prove: true };
    world.offers = offers.map((one) => (one === had ? { ...one, ...better, note: note ?? one.note } : one));
  } else {
    const offer = {
      offer_id: offerId,
      req_id: clause.req_id,
      clause_ref: clause.clause_ref,
      clause_page: clause.page,
      quote: clause.quote,
      stands: true,
      title: hit.title,
      passage: hit.excerpt,
      page: hit.page,
      doc_date: hit.doc_date,
      ownership,
      may_prove: true,
      note,
      by_person: world.session.person,
      offered_at: SAMPLE_NOW,
      withheld: null,
    };
    world.offers = [offer, ...offers];
  }
  return offersReply(world);
}

function requireOwnedPublishedTarget(world: MemoryWorld, reqId: string): WireRequirement {
  const mine = ownSections(world);
  const target = world.desk.requirements.find((q) => q.req_id === reqId);
  const sees = (sec: Section) => target?.section_id === sec.section_id || target?.shared_with.includes(sec.section_id);
  if (!target || !mine.some(sees)) throw refusal("not_found");
  const section = mine.find((sec) => sec.section_id === target.section_id);
  if (!section || !isPublishedSection(section)) throw refusal("not_allowed");
  if (target.superseded !== null) throw refusal("refused");
  return target;
}

function handleUpdateStatus(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const reqId = String(args?.reqId ?? "");
  const status = String(args?.status ?? "") as RequirementStatus;
  if (status === "extracted" || status === "assigned") throw refusal("invalid");
  const target = requireOwnedPublishedTarget(world, reqId);
  if (target.override_reason === null) {
    target.status = status;
  }
  recordClaim(world, { ...target, status });
  recomputeWorldReadiness(world);
  return ownWorkspace(world, target.section_id);
}

function handleAttachEvidence(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const reqId = String(args?.reqId ?? "");
  const target = requireOwnedPublishedTarget(world, reqId);
  const file = args?.contentHash;
  // A person who attaches a list of references means to show the clients that it names.
  if (isHeld(world, (hit) => hit.content_hash === file && hit.is_file_held)) throw refusal("held_back");
  const ev = {
    evidence_id: id(900 + nextSeq()),
    form: (args?.form ?? "whole_file") as EvidenceForm,
    content_hash: String(args?.contentHash ?? hash("fe")),
    doc_date: (args?.docDate ?? null) as string | null,
    expires_on: (args?.expiresOn ?? null) as string | null,
  };
  const validNew = ev.expires_on === null || ev.expires_on >= world.today;
  target.evidence = [...target.evidence, ev];
  if (validNew) {
    if (target.override_reason === null) target.status = "met";
    recordClaim(world, { ...target, status: "met" });
    world.desk.missing_items = world.desk.missing_items.map((item) =>
      item.req_id === reqId && (item.status === "open" || item.status === "requested")
        ? { ...item, status: "resolved" as const, resolved_at: SAMPLE_NOW, evidence: ev }
        : item,
    );
  } else {
    if (target.status === "extracted" || target.status === "assigned") {
      target.status = "in_progress";
      recordClaim(world, target);
    }
  }
  recomputeWorldReadiness(world);
  return ownWorkspace(world, target.section_id);
}

function handleLogMissingItem(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const reqId = String(args?.reqId ?? "");
  const brief = String(args?.brief ?? "").trim();
  if (!brief) throw refusal("invalid");
  const target = requireOwnedPublishedTarget(world, reqId);
  if (!isAsked(target)) throw refusal("refused");
  const alreadyOpen = world.desk.missing_items.some(
    (item) => item.req_id === reqId && (item.status === "open" || item.status === "requested"),
  );
  if (alreadyOpen) throw refusal("refused");
  world.desk.missing_items.push({
    item_id: id(950 + nextSeq()),
    req_id: reqId,
    brief,
    required_format: null,
    standard_ref: null,
    source_hint: null,
    owner_key_id: world.session.key_id,
    status: "open",
  });
  return ownWorkspace(world, target.section_id);
}

/** The open item under this ID, replaced by what `change` makes of it. */
function changeOpenItem(world: MemoryWorld, itemId: unknown, change: (item: Item) => Item): Item {
  const at = world.desk.missing_items.findIndex((item) => item.item_id === itemId);
  const item = world.desk.missing_items[at];
  if (!item) throw refusal("not_found");
  if (item.status !== "open" && item.status !== "requested") throw refusal("refused");
  const changed = change(item);
  world.desk.missing_items[at] = changed;
  return changed;
}

function handleRequestMissingItem(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  return changeOpenItem(world, args?.itemId, (item) => {
    if (world.session.role === "department_lead") requireOwnedPublishedTarget(world, item.req_id);
    if (item.status !== "open") throw refusal("refused");
    return { ...item, status: "requested" };
  });
}

function handleWaiveMissingItem(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const reason = String(args?.reason ?? "").trim();
  if (!reason) throw refusal("invalid");
  const { key_id } = world.session;
  const { req_id, brief, status } = changeOpenItem(world, args?.itemId, (item) => item);
  const what = { kind: "item_waived" as const, brief, was_requested: status === "requested" };
  recordChange(world, { reqId: req_id, what, reason, at: SAMPLE_NOW });
  return changeOpenItem(world, args?.itemId, (item) => ({ ...item, status: "waived", reason, waived_by: key_id }));
}

function handleMoveRequirement(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  const requirement = world.desk.requirements.find((q) => q.req_id === args?.reqId);
  const to = world.desk.sections.find((sec) => sec.section_id === args?.toSectionId);
  if (!requirement || !to) throw refusal("not_found");
  if (world.desk.tender.status === "approved") throw refusal("refused");
  if (requirement.override_reason !== null && world.session.role !== "authority") throw refusal("not_allowed");
  const from = world.desk.sections.find((sec) => sec.section_id === requirement.section_id);
  // Sorting the clauses before anyone wrote is no change to the bid.
  if (from !== to && ((from?.versions.length ?? 0) > 0 || requirement.override_reason !== null)) {
    const what = { kind: "moved" as const, to: to.department, dropped: requirement.status };
    recordChange(world, { reqId: requirement.req_id, what, reason: null, at: SAMPLE_NOW });
  }
  Object.assign(requirement, {
    section_id: to.section_id,
    status: "assigned",
    evidence: [],
    override_reason: null,
    shared_with: requirement.shared_with.filter((section) => section !== to.section_id),
  });
  for (const item of world.desk.missing_items) {
    const open = item.status === "open" || item.status === "requested";
    if (item.req_id === requirement.req_id && open && item.owner_key_id === from?.owner_key_id) {
      item.owner_key_id = to.owner_key_id;
    }
  }
  recomputeWorldReadiness(world);
  return world.desk;
}

function handleSetMilestone(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const label = String(args?.name ?? "").trim();
  const dueAt = Number(args?.dueMs);
  const deadline = world.desk.tender.confirmed?.deadline;
  if (!label) throw refusal("invalid");
  if (!deadline || dueAt >= deadline.at) throw refusal("refused");
  const { milestones } = world.readinessDetail;
  const changed = milestones.find((m) => m.milestone_id === args?.milestoneId);
  if (args?.milestoneId && !changed) throw refusal("not_found");
  if (changed) Object.assign(changed, { label, due_at: dueAt });
  else milestones.push({ milestone_id: id(980 + nextSeq()), label, due_at: dueAt, department: null });
  return world.readinessDetail;
}

function handlePublishable(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const ws = ownWorkspace(world, args?.sectionId);
  const publishable = Boolean(args?.publishable);
  const nextStatus = publishable ? "published" : "drafting";
  const deskSec = world.desk.sections.find((sec) => sec.section_id === ws.section.section_id);
  if (deskSec) deskSec.status = nextStatus;
  ws.section.status = nextStatus;
  return ws;
}

function syncOperationsSnapshot(world: MemoryWorld): WireOperations {
  world.operations.tender_id = world.desk.tender.tender_id;
  world.operations.tender_title = world.desk.tender.title;
  world.operations.critical = world.desk.tender.critical;
  world.operations.deadline_confirmed = world.desk.tender.confirmed !== null;
  return world.operations;
}

function handleConfirmOrChangeDeadline(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const deadlineMs = Number(args?.deadlineMs);
  const tz = String(args?.tz ?? "").trim();
  const method = String(args?.submissionMethod ?? "").trim();
  if (!Number.isSafeInteger(deadlineMs) || !tz || !method) throw refusal("invalid");
  const prev = world.desk.tender.confirmed?.deadline;
  if (prev && prev.at === deadlineMs && prev.tz === tz) throw refusal("refused");
  if (prev) {
    world.readinessDetail.deadline_changes.push({
      from_at: prev.at,
      from_tz: prev.tz,
      to_at: deadlineMs,
      to_tz: tz,
      reason: null,
      changed_at: SAMPLE_NOW,
    });
  }
  world.desk.tender.confirmed = {
    deadline: { at: deadlineMs, tz },
    submission_method: method,
    confirmed_by: world.session.key_id,
    confirmed_at: SAMPLE_NOW,
  };
  world.alertsDelivery.deadline = { at: deadlineMs, tz };
  world.operations.in_app_alerts.unshift({
    code: "N-02",
    detail: { kind: "deadline_updated", tender_title: world.desk.tender.title },
    created_at: SAMPLE_NOW,
  });
  return syncOperationsSnapshot(world);
}

function answerStatusFor(reqItem: WireRequirement, today: string) {
  const { score } = scoreLineFor(reqItem, today);
  if (score === "full") return "met" as const;
  if (reqItem.status === "met" && reqItem.evidence.length > 0) return "not_met" as const;
  if (score !== "zero") return "partly_met" as const;
  return reqItem.status === "not_found" ? ("not_found" as const) : ("not_met" as const);
}

function handleInterrogateTender(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const query = String(args?.question ?? "").trim();
  if (!query) throw refusal("invalid");
  const terms = query
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((w) => w.length >= 2);
  const scopedReqs =
    world.session.role === "department_lead" ? ownWorkspace(world).requirements : world.desk.requirements;
  let best: { req: WireRequirement; hits: number } | null = null;
  for (const r of scopedReqs) {
    if (r.superseded !== null) continue;
    const hay = `${r.clause_ref ?? ""} ${r.quote}`.toLowerCase();
    const hits = terms.filter((t) => hay.includes(t)).length;
    if (hits > 0 && (!best || hits > best.hits)) best = { req: r, hits };
  }
  if (!best) {
    return {
      status: "not_found" as const,
      req_id: null,
      clause_ref: null,
      page: null,
      evidence_count: 0,
      confidence: "low" as const,
      needs_review: true,
    };
  }
  const status = answerStatusFor(best.req, world.today);
  const confidence = best.hits >= 2 ? ("high" as const) : ("medium" as const);
  return {
    status,
    req_id: best.req.req_id,
    clause_ref: best.req.clause_ref,
    page: best.req.page,
    evidence_count: best.req.evidence.length,
    confidence,
    needs_review: confidence !== "high" || status !== "met",
  };
}

function handleAppLockAction(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const action = String(args?.action ?? "");
  const code = typeof args?.passcode === "string" ? args.passcode : "";
  const timeout = typeof args?.timeoutMinutes === "number" ? args.timeoutMinutes : 15;
  switch (action) {
    case "status":
      return world.operations.app_lock;
    case "lock":
      if (world.operations.app_lock.configured) world.operations.app_lock.locked = true;
      return world.operations.app_lock;
    case "configure":
      if (world.operations.app_lock.locked) throw refusal("denied");
      if ([...code].length < 15) throw refusal("invalid");
      world.appLockPasscode = code;
      world.operations.app_lock = {
        configured: true,
        locked: false,
        timeout_minutes: Math.max(1, Math.min(240, timeout)),
      };
      return world.operations.app_lock;
    case "unlock":
      if (!code || world.appLockPasscode !== code) throw refusal("not_allowed");
      world.operations.app_lock.locked = false;
      return world.operations.app_lock;
    default:
      throw refusal("invalid");
  }
}

/** The words that make a line a duty, as far as the sample data goes. The Rust core has the full rules. */
const DUTY = /\b(shall|must|doit|doivent)\b/i;

/** The lock can come while a file dialog is open or a file is read (FR-74). */
function refuseWhenLocked(world: MemoryWorld) {
  if (world.operations.app_lock.locked) throw refusal("denied");
}

async function handleIngestFile(
  world: MemoryWorld,
  file: File | undefined,
  amends: string | null,
  nextSeq: () => number,
) {
  if (!file) throw refusal("not_found");
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  if (!BEFORE_SUBMISSION.has(world.desk.tender.status)) throw refusal("refused");
  const main = world.readinessDetail.documents.find((d) => d.doc_id === amends);
  if (amends !== null && main?.kind !== "main") throw refusal("not_found");
  // A browser has no document reader, so this version says so and invents nothing.
  if (!/\.(txt|text|md|markdown)$/i.test(file.name)) throw refusal("file_type_not_read");
  const bytes = await file.arrayBuffer().catch(() => {
    throw refusal("file_not_opened");
  });
  refuseWhenLocked(world);
  if (!BEFORE_SUBMISSION.has(world.desk.tender.status)) throw refusal("refused");
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw refusal("invalid");
  }
  if (text.trim() === "") throw refusal("invalid");
  world.ingestedTexts ??= [];
  if (world.ingestedTexts.includes(text)) throw refusal("already_added");
  world.ingestedTexts.push(text);
  const fileName = file.name;
  const docId = id(700 + nextSeq());
  const duties = text
    .split(/\r?\n+/)
    .map((line) => line.trim())
    .filter((line) => DUTY.test(line));
  const nextAddendum =
    world.readinessDetail.documents.reduce(
      (max, d) => (d.kind === "addendum" && d.addendum_no > max ? d.addendum_no : max),
      0,
    ) + 1;
  world.readinessDetail.documents.push(
    amends
      ? {
          doc_id: docId,
          file_name: fileName,
          sha256: hash("cc"),
          pages: 1,
          kind: "addendum",
          addendum_no: nextAddendum,
          readability: { pages_scanned: 1, pages_unreadable: 0, password_protected: false, ocr_confidence: null },
          received_at: SAMPLE_NOW,
        }
      : {
          doc_id: docId,
          file_name: fileName,
          sha256: hash("cd"),
          pages: 1,
          kind: "main",
          readability: { pages_scanned: 1, pages_unreadable: 0, password_protected: false, ocr_confidence: null },
          received_at: SAMPLE_NOW,
        },
  );
  let added = 0;
  for (const quote of duties) {
    added += 1;
    const clause = /^(?:clause\s+)?(\d+(?:\.\d+)*)/i.exec(quote)?.[1] ?? `NEW.${added}`;
    world.desk.requirements.push(
      req(id(800 + nextSeq()), ids.section.core, 1, clause, quote, {
        doc_id: docId,
        status: "assigned",
      }),
    );
  }
  if (amends) {
    world.operations.in_app_alerts.unshift({
      code: "N-08",
      detail: { kind: "addendum_updated", added, changed: 0, removed: 0 },
      created_at: SAMPLE_NOW,
    });
  }
  applyComponents(world);
  recomputeWorldReadiness(world);
  return { doc_id: docId, file_name: fileName, requirements_added: added, superseded_count: 0, pages_unreadable: 0 };
}

function handleRecordOutcome(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const outcome = String(args?.outcome) as TenderOutcome;
  const debrief = String(args?.debrief).trim();
  const baselineHours = Number(args?.baselineHours);
  const actualHours = Number(args?.actualHours);
  const contractValueBand = (args?.contractValueBand ?? null) as string | null;
  const currency = (args?.currency ?? null) as string | null;
  const lostBecause = outcome === "won" ? null : ((args?.lostBecause ?? null) as LossReason | null);
  if (outcome === "no_bid" && world.desk.tender.status === "submitted") {
    throw refusal("refused");
  }
  if (
    (outcome === "won" || outcome === "lost") &&
    world.desk.tender.status !== "approved" &&
    world.desk.tender.status !== "submitted"
  ) {
    throw refusal("refused");
  }
  world.desk.tender.status = "closed";
  world.desk.tender.outcome = outcome;
  world.desk.tender.lost_because = lostBecause;
  world.desk.tender.closed_at = SAMPLE_NOW;
  world.desk.tender.retention_until = SAMPLE_NOW + world.operations.retention.days * 86_400_000;
  world.operations.retention.ends_at = world.desk.tender.retention_until;
  world.operations.success_log.unshift({
    tender_id: world.desk.tender.tender_id,
    title: world.desk.tender.title,
    outcome,
    score_bps: world.desk.readiness.basis_points,
    debrief,
    pack_loaded_at: world.desk.tender.created_at,
    first_draft_at: created + 86_400_000,
    go_reached_at: null,
    approved_at: null,
    submitted_at: world.desk.tender.submitted_at,
    baseline_hours: baselineHours,
    actual_hours: actualHours,
    hours_saved: Math.max(0, baselineHours - actualHours),
    hours_delta: baselineHours - actualHours,
    recorded_at: SAMPLE_NOW,
    buyer: world.desk.tender.buyer,
    jurisdiction: world.desk.tender.jurisdiction,
    contract_value_band: contractValueBand,
    currency,
    loss_reason_code: lostBecause,
    addendum_count: world.readinessDetail.documents.filter((d) => d.kind === "addendum").length,
    deadline_revision_count: world.readinessDetail.deadline_changes.length,
    override_count: world.desk.requirements.filter((q) => q.override_reason !== null).length,
    gate_blocks_at_submit: world.desk.readiness.sections.reduce((acc, s) => acc + s.gate_open, 0),
  });
  return syncOperationsSnapshot(world);
}

function recordRatingCount(world: MemoryWorld, department: string, useful: boolean, forgotten: boolean) {
  const existing = world.pilotMetrics.useful_forgotten.find((row) => row.department === department);
  if (existing) {
    if (useful && forgotten) existing.useful_forgotten += 1;
    else if (useful) existing.useful_known += 1;
    else existing.not_useful += 1;
    existing.total_rated += 1;
    return;
  }
  world.pilotMetrics.useful_forgotten.push({
    department: department as MemoryWorld["pilotMetrics"]["useful_forgotten"][number]["department"],
    useful_known: useful && !forgotten ? 1 : 0,
    useful_forgotten: useful && forgotten ? 1 : 0,
    not_useful: useful ? 0 : 1,
    total_rated: 1,
  });
}

function handleRateHeritageMatch(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const ws = ownWorkspace(world, args?.sectionId);
  const contentHash = String(args?.contentHash ?? "");
  const useful = Boolean(args?.useful);
  const forgotten = Boolean(args?.forgotten);
  if (forgotten && !useful) throw refusal("invalid");
  for (const hit of world.heritageCorpus[ws.section.department] ?? []) {
    if (hit.content_hash === contentHash) {
      hit.rated_useful = useful;
      hit.rated_forgotten = forgotten;
    }
  }
  recordRatingCount(world, ws.section.department, useful, forgotten);
  return { content_hash: contentHash, department: ws.section.department, useful, forgotten };
}

function blindTestOf(world: MemoryWorld): WirePilotMetrics["blind_test"] {
  const { bid_pack, round, suggestions } = world.finalPolish;
  const without = { agreed_gap_bp: null, scored: [], has_packs: Object.keys(world.blindGaps ?? {}).length > 0 };
  if (bid_pack === null) return { ...without, state: "not_released" };
  const lines = world.desk.readiness.sections.flatMap((section) => section.lines.map((line) => line.req_id));
  const answersALine = suggestions.some((item) => item.state === "released" && lines.includes(item.req_id));
  if (!answersALine) return { ...without, state: "unchanged" };
  return {
    ...without,
    state: "ready",
    agreed_gap_bp: world.blindGaps?.[round] ?? null,
    scored: scoredIn(world, round),
  };
}

function scoredIn(world: MemoryWorld, round: number) {
  const { tender_id } = world.desk.tender;
  const scores = world.pilotMetrics.blind_scores.filter((one) => one.tender_id === tender_id && one.round === round);
  return scores.map((one) => one.evaluator).sort((a, b) => a - b);
}

function pilotMetricsReply(world: MemoryWorld): WirePilotMetrics {
  return { ...world.pilotMetrics, blind_test: blindTestOf(world) };
}

function handleSaveBlindPack(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  if (blindTestOf(world).state !== "ready") throw refusal("refused");
  const gap = Number(args?.agreedGapBp);
  if (!(gap >= 1 && gap <= 10_000)) throw refusal("invalid");
  // The first pack of a round fixes the gap, before anybody can know a score.
  world.blindGaps = { [world.finalPolish.round]: gap, ...world.blindGaps };
  return { file_name: `${world.finalPolish.tender_title} - evaluator ${args?.evaluator}.zip` };
}

/** Reads the sheet that a test picked. Without one it is the sheet of the next evaluator, filled in. */
function handleReadBlindSheet(world: MemoryWorld): WireBlindSheet | null {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  if (world.pickedSheet !== undefined) return world.pickedSheet;
  const latest = Object.entries(world.blindGaps ?? {}).at(-1);
  if (!latest) return { outcome: "not_ours" };
  const [round, agreed_gap_bp] = [Number(latest[0]), latest[1]];
  const evaluator = scoredIn(world, round).includes(1) ? 2 : 1;
  const { tender_id } = world.desk.tender;
  const { overall_basis_points, tender_title } = world.finalPolish;
  const [original_bp, polished_bp] = evaluator === 1 ? [7_400, 8_900] : [7_900, 8_600];
  const rail_bp = overall_basis_points ?? 0;
  world.pilotMetrics.blind_scores = [
    ...world.pilotMetrics.blind_scores.filter(
      (one) => one.tender_id !== tender_id || one.round !== round || one.evaluator !== evaluator,
    ),
    {
      tender_id,
      title: tender_title,
      round,
      evaluator,
      original_bp,
      polished_bp,
      rail_bp,
      agreed_gap_bp,
      is_within_gap: Math.abs(rail_bp - polished_bp) <= agreed_gap_bp,
      no_answer_found: 0,
    },
  ];
  world.pilotMetrics.dataset_kind = "pilot";
  return { outcome: "recorded", evaluator };
}

/** The part of a kotev-eval report that the core reads. */
const EvalRatio = z.object({ part: z.number().int(), whole: z.number().int() });
const EvalReport = z.object({
  set: z.string(),
  overall: z.object({
    mandatory_recall: EvalRatio,
    decoys_not_found: EvalRatio,
    confident_wrong_met: z.number().int(),
  }),
});

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

function handleImportEvalReport(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const report = EvalReport.safeParse(parseJson(String(args?.payload ?? "")));
  if (!report.success) throw refusal("invalid");
  const { set, overall } = report.data;
  const datasetKind = String(args?.datasetKind ?? "synthetic") === "pilot" ? "pilot" : "synthetic";
  if (datasetKind === "pilot") world.pilotMetrics.dataset_kind = "pilot";
  world.pilotMetrics.benchmark_runs.unshift({
    fixture_id: `kotev-eval ${set} set`,
    dataset_kind: datasetKind,
    mode: String(args?.mode ?? "Local CPU"),
    requirements_scored: overall.mandatory_recall.whole,
    confident_wrong_met: overall.confident_wrong_met,
    decoy_passed: overall.decoys_not_found.part,
    decoy_total: overall.decoys_not_found.whole,
    median_tok_s_hundredths: (args?.medianToksHundredths ?? null) as number | null,
    peak_rss_mib: (args?.peakRssMib ?? null) as number | null,
    brier_bp: 180,
    ece_bp: 120,
    macro_f1_bp: 9850,
    measured_on: String(args?.measuredOn ?? "2026-12-20"),
  });
  return pilotMetricsReply(world);
}

function computeModeBReadiness(m: WireModeBStatus): WireModeBStatus["readiness"] {
  if (m.mode_a_lock) return "locked_mode_a";
  if (!m.provider_name || !m.base_url || !m.model) return "unconfigured";
  if (!m.contract_verified) return "unverified";
  if (!m.has_api_key) return "missing_api_key";
  return "ready";
}

function modeBBlockedReason(
  m: WireModeBStatus,
  includesNeverSend: boolean,
): "mode_a_locked" | "provider_not_verified" | "missing_api_key" | "never_send_item" | null {
  if (m.mode_a_lock) return "mode_a_locked";
  if (!m.contract_verified || !m.base_url || !m.model) return "provider_not_verified";
  if (!m.has_api_key) return "missing_api_key";
  if (includesNeverSend) return "never_send_item";
  return null;
}

const NEVER_SEND_RE =
  /(?<![\p{L}\p{N}])(curriculum vitae|cv|resume|passport|passeport|national id|pi[eè]ce d['’]identit[eé]|carte d['’]identit[eé]|bank account|compte bancaire|account number|iban|rib|swift code|salary|salaire|unit rate|unit price|prix unitaire|price schedule|bordereau des prix|bill of quantities|boq|confidential pricing|tarification confidentielle|never send|bvn|nin|tin|tax id)(?![\p{L}\p{N}])/iu;

function redactModeBText(raw: string): { redacted: string; count: number } {
  let count = 0;
  const sub = (text: string, re: RegExp, tag: string) =>
    text.replace(re, () => {
      count += 1;
      return tag;
    });
  let out = sub(
    raw,
    /(?:(?:[A-Za-z_][\w-]*=)?(?:file:\/\/\S+|(?:[A-Za-z]:\\|\\\\)[^\r\n]*?\\[^\s,;)]+|[A-Za-z]:\/\S+|~\/\S+|\/(?!\/)[^\s/]+\/\S+))/g,
    "[REDACTED:PATH]",
  );
  out = sub(out, /[\w.+-]+@[\w-]+\.[\w.-]+/g, "[REDACTED:EMAIL]");
  out = sub(out, /\b(?:\d{1,3}\.){3}\d{1,3}\b/g, "[REDACTED:IP]");
  out = sub(
    out,
    /(?:[$€£₦]\s?\d[\d.,]*|\d[\d.,]*\s?[$€£₦]|\b(?:USD|EUR|GBP|NGN|XOF|XAF)\s*\d[\d.,kKmMbB]*|\b\d[\d.,kKmMbB]*\s*(?:USD|EUR|GBP|NGN|XOF|XAF)\b)/gi,
    "[REDACTED:AMOUNT]",
  );
  out = sub(out, /(?:\+\d[\d ()-]{7,}\d|\b\d{3}-\d{3}-\d{4}\b|\b\d{10,15}\b)/g, "[REDACTED:PHONE]");
  return { redacted: out, count };
}

function deterministicHashHex(text: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b9;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 0x01000193) >>> 0;
    h2 = Math.imul(h2 ^ (ch + i), 0x85ebca6b) >>> 0;
  }
  return `${h1.toString(16).padStart(8, "0")}${h2.toString(16).padStart(8, "0")}`.repeat(4);
}

function validModeBUrl(raw: string): boolean {
  try {
    const u = new URL(raw);
    if (!u.hostname || u.username || u.password || u.search || u.hash) return false;
    const loopback =
      /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(u.hostname) || u.hostname === "::1" || u.hostname === "[::1]";
    return u.protocol === "https:" || (u.protocol === "http:" && loopback);
  } catch {
    return false;
  }
}

function applyModeBProvider(world: MemoryWorld, name: string, baseUrl: string, model: string, verified: boolean) {
  if (name || baseUrl || model) {
    if (!name || !baseUrl || !model || !validModeBUrl(baseUrl)) throw refusal("invalid");
    const sameProvider =
      world.modeB.provider_name === name && world.modeB.base_url === baseUrl && world.modeB.model === model;
    world.modeB.provider_name = name;
    world.modeB.base_url = baseUrl;
    world.modeB.model = model;
    world.modeB.contract_verified = verified;
    world.modeB.contract_verified_at = verified
      ? sameProvider
        ? (world.modeB.contract_verified_at ?? SAMPLE_NOW)
        : SAMPLE_NOW
      : null;
  } else if (!verified) {
    world.modeB.provider_name = null;
    world.modeB.base_url = null;
    world.modeB.model = null;
    world.modeB.contract_verified = false;
    world.modeB.contract_verified_at = null;
  }
}

/** A standard build has no Mode B, and its core refuses every command of it. */
function requireModeB(world: MemoryWorld) {
  if (world.modeB.readiness === "not_in_this_build") throw refusal("refused");
}

function handleConfigureModeB(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  requireModeB(world);
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const modeALock = Boolean(args?.modeALock);
  const name = typeof args?.providerName === "string" ? args.providerName.trim() : "";
  const baseUrl = typeof args?.baseUrl === "string" ? args.baseUrl.trim() : "";
  const model = typeof args?.model === "string" ? args.model.trim() : "";
  applyModeBProvider(world, name, baseUrl, model, Boolean(args?.contractVerified));

  if (typeof args?.apiKey === "string") {
    world.modeB.has_api_key = args.apiKey.trim().length > 0;
  }
  world.modeB.mode_a_lock = modeALock;
  world.modeB.readiness = computeModeBReadiness(world.modeB);
  world.modeB.external_send_count = world.operations.external_send_count;
  world.pendingModeBPreview = null;
  return world.modeB;
}

function findAuthorisedReq(world: MemoryWorld, reqId: string): WireRequirement {
  const req = world.desk.requirements.find((r) => r.req_id === reqId);
  if (!req) throw refusal("not_found");
  if (world.session.role === "department_lead") {
    const ws = ownWorkspace(world);
    if (req.section_id !== ws.section.section_id) throw refusal("not_allowed");
  }
  return req;
}

function handlePreviewOnlineDraft(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  requireModeB(world);
  const reqId = String(args?.reqId ?? "");
  const reason = String(args?.reason ?? "") as OnlineDraftReason;
  const req = findAuthorisedReq(world, reqId);
  const prior = typeof args?.priorDraft === "string" ? args.priorDraft.trim() : "";
  const guidance = typeof args?.guidance === "string" ? args.guidance.trim() : "";
  const parts = [`Reason: ${reason}`, `Clause ${req.clause_ref ?? "unnumbered"}: ${req.quote}`];
  if (prior) parts.push(`Existing local draft to replace or fix:\n${prior}`);
  if (guidance) parts.push(`Drafting guidance:\n${guidance}`);
  const raw = parts.join("\n\n");
  const includesNeverSend = NEVER_SEND_RE.test(raw);
  const { redacted, count } = redactModeBText(raw);
  const excerptHash = deterministicHashHex(redacted);
  const blockedReason = modeBBlockedReason(world.modeB, includesNeverSend);
  world.pendingModeBPreview =
    blockedReason === null
      ? { reqId: req.req_id, reason, redactedExcerpt: redacted, excerptHash, redactions: count }
      : null;
  return {
    tender_id: world.desk.tender.tender_id,
    req_id: req.req_id,
    reason,
    provider_name: world.modeB.provider_name,
    model: world.modeB.model,
    redacted_excerpt: redacted,
    excerpt_hash: excerptHash,
    redactions: count,
    includes_never_send_item: includesNeverSend,
    blocked_reason: blockedReason,
  };
}

function consumeMatchingModeBPreview(
  world: MemoryWorld,
  reqId: string,
  reason: OnlineDraftReason,
  redactedExcerpt: string,
  actualHash: string,
  redactions: number,
): boolean {
  const pending = world.pendingModeBPreview ?? null;
  world.pendingModeBPreview = null;
  return (
    pending !== null &&
    pending.reqId === reqId &&
    pending.reason === reason &&
    pending.redactedExcerpt === redactedExcerpt &&
    pending.excerptHash === actualHash &&
    pending.redactions === redactions
  );
}

function handleGenerateOnlineDraft(
  world: MemoryWorld,
  args: Record<string, unknown> | undefined,
  nextSeq: () => number,
) {
  requireModeB(world);
  const reqId = String(args?.reqId ?? "");
  const reason = String(args?.reason ?? "") as OnlineDraftReason;
  const redactedExcerpt = String(args?.redactedExcerpt ?? "");
  const expectedHash = String(args?.expectedExcerptHash ?? "");
  const redactions = Number(args?.redactions ?? 0);
  const previewConfirmed = Boolean(args?.previewConfirmed);
  const saveAsSuggestion = Boolean(args?.saveAsSuggestion);

  const req = findAuthorisedReq(world, reqId);
  const actualHash = deterministicHashHex(redactedExcerpt);
  const matchesPending = consumeMatchingModeBPreview(
    world,
    req.req_id,
    reason,
    redactedExcerpt,
    actualHash,
    redactions,
  );
  const residual = redactModeBText(redactedExcerpt).count;
  const includesNeverSend = NEVER_SEND_RE.test(redactedExcerpt);
  const blocked = modeBBlockedReason(world.modeB, includesNeverSend);
  if (!previewConfirmed || !matchesPending || actualHash !== expectedHash || residual > 0 || blocked !== null) {
    throw refusal("refused");
  }
  const providerName = world.modeB.provider_name ?? "Verified Mode B";
  const model = world.modeB.model ?? "online-model";
  const draftText = `Compliant response draft for clause ${req.clause_ref ?? "unnumbered"} (${reason.replaceAll("_", " ")}): The Contractor shall implement documented controls meeting the stated specification [VERIFY: insert organisation certificate reference, effective date, and responsible sign-off].`;
  const caveats = [
    "External online draft (Mode B): verify all statements against your organisation's authoritative records before submission.",
    "Attach valid, unexpired supporting evidence before changing requirement status to Met (C-04).",
  ];

  world.operations.external_send_count += 1;
  world.modeB.external_send_count = world.operations.external_send_count;

  let suggestionId: string | null = null;
  if (saveAsSuggestion && world.session.role === "authority") {
    suggestionId = id(200 + nextSeq());
    const section = world.desk.sections.find((s) => s.section_id === req.section_id);
    const department = section?.department ?? "core_technical";
    const sourceLabel = `External · Online draft (Mode B) (${providerName} - ${model})`;
    world.finalPolish.suggestions.unshift({
      suggestion_id: suggestionId,
      req_id: req.req_id,
      clause_ref: req.clause_ref,
      doc_id: req.doc_id,
      page: req.page,
      department,
      round: world.finalPolish.round,
      anchor: `Clause ${req.clause_ref ?? "unnumbered"} — Online draft (Mode B)`,
      original_excerpt: req.quote,
      text: draftText,
      origin: "external",
      external_meta: {
        source: `Online draft (Mode B: ${providerName})`,
        jurisdiction: null,
        effective_date: world.today,
      },
      sources: [
        {
          source_ref: sourceLabel,
          title: sourceLabel,
          doc_id: null,
          page: 1,
          doc_date: world.today,
          stale: false,
          ownership: null,
          passage: null,
          offered_by: null,
        },
      ],
      checks: { freshness: true, confidentiality: true, consistency: true, coverage: false },
      state: "failed_checks",
      decided: null,
      lost_proof: null,
      refusal_reason: "External online draft requires local source verification before acceptance (C-09).",
    });
  }

  return {
    tender_id: world.desk.tender.tender_id,
    req_id: req.req_id,
    reason,
    provider_name: providerName,
    model,
    origin_label: "External · Online draft (Mode B)",
    draft_text: draftText,
    caveats,
    excerpt_hash: actualHash,
    redactions,
    suggestion_id: suggestionId,
  };
}

function handleExportAnalyticsBundle(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const format = String(args?.format ?? "").toLowerCase();
  if (format !== "json" && format !== "csv") throw refusal("invalid");
  const payload =
    format === "json"
      ? JSON.stringify(
          {
            schema_version: 2,
            generated_at: SAMPLE_NOW,
            tender_id: world.desk.tender.tender_id,
            dataset_kind: world.pilotMetrics.dataset_kind,
            blind_scores: world.pilotMetrics.blind_scores.map(({ title: _, is_within_gap: __, ...score }) => score),
            operational_analytics: world.pilotMetrics.operational_analytics,
          },
          null,
          2,
        )
      : [
          "section,key,metric,value",
          `portfolio,outcomes,total_logged,${world.operations.success_log.length}`,
          `advisory,current,open_gates,${world.readinessDetail.bid_advisory.open_gate_count}`,
          ...world.pilotMetrics.blind_scores.map(
            (score) =>
              `blind_test,${score.tender_id}:${score.round}:${score.evaluator},polished_bp,${score.polished_bp}`,
          ),
        ].join("\n");
  return {
    format: format as "json" | "csv",
    generated_at: SAMPLE_NOW,
    device_id: id(90),
    payload_sha256: hash("ee"),
    signature_hex: "f".repeat(128),
    payload,
  };
}

function primaryWorkpackSummary(world: MemoryWorld): WireWorkpackSummary {
  const t = world.desk.tender;
  const publishedSections = world.desk.sections.filter(
    (sec) => sec.status === "published" || sec.status === "with_authority" || sec.status === "reviewed",
  ).length;
  const publishedVersions = world.desk.sections.reduce((acc, sec) => acc + sec.versions.length, 0);
  return {
    tender_id: t.tender_id,
    title: t.title,
    buyer: t.buyer,
    reference_no: t.reference_no,
    jurisdiction: t.jurisdiction,
    status: t.status,
    critical: t.critical,
    key_epoch: t.key_epoch,
    published_sections: publishedSections,
    total_sections: world.desk.sections.length,
    published_versions: publishedVersions,
    my_departments: ownSections(world).map((sec) => sec.department),
    created_at: t.created_at,
  };
}

function handleListWorkpacks(world: MemoryWorld) {
  const list: WireWorkpackSummary[] = [];
  if (world.session.current_tender_id !== null) {
    list.push(primaryWorkpackSummary(world));
  }
  for (const extra of world.extraWorkpacks ?? []) {
    if (!list.some((item) => item.tender_id === extra.tender_id)) {
      list.push(extra);
    }
  }
  list.sort((a, b) => b.created_at - a.created_at || a.tender_id.localeCompare(b.tender_id));
  return {
    transport_mode: placeOf(world).kind === "hosted_api" ? ("hosted_api" as const) : ("shared_folder" as const),
    current_tender_id: world.session.current_tender_id,
    workpacks: list,
  };
}

/** What the last pass found, as the Alerts screen reads it. */
function syncIntegrity(world: MemoryWorld): WireAlertsDelivery["sync_integrity"] {
  const pass = world.sync.last_pass;
  return {
    sync_end: pass?.sync_end ?? null,
    n_17: pass?.n_17 ?? false,
    left_out: pass?.left_out ?? false,
    n_19: pass?.n_19 ?? false,
    clock_offset_minutes: world.clockOffsetMinutes,
    succession_unchecked: pass?.succession_unchecked ?? 0,
    workpack_store_mode: placeOf(world).kind === "hosted_api" ? "hosted_api" : "shared_folder",
    last_pass_failure: pass?.failure?.code ?? null,
    n_17_objects: pass?.n_17_objects ?? [],
    from_a_newer_app: pass?.from_a_newer_app ?? 0,
  };
}

function handleSyncWorkpack(world: MemoryWorld) {
  const offline = !world.sync.online;
  if (!offline) {
    world.sync.last_synced_at = SAMPLE_NOW;
    world.sync.unsent = 0;
  }
  const publishedVersions = world.desk.sections.reduce((acc, sec) => acc + sec.versions.length, 0);
  return {
    sync: world.sync,
    pushed_objects: offline ? 0 : Math.max(1, publishedVersions),
    pulled_events: offline ? 0 : world.desk.requirements.length,
    pulled_sections: offline ? 0 : publishedVersions,
    failed_workpacks: 0,
    offline,
  };
}

function decodeBase64Length(contentBase64: string): number {
  const trimmed = contentBase64.trim();
  if (!trimmed || trimmed.length > 5_600_000 || trimmed.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(trimmed)) {
    throw refusal("invalid");
  }
  try {
    const raw = atob(trimmed);
    if (raw.length === 0 || raw.length > 4 * 1024 * 1024) throw refusal("invalid");
    return raw.length;
  } catch {
    throw refusal("invalid");
  }
}

function handlePublishSectionVersion(
  world: MemoryWorld,
  args: Record<string, unknown> | undefined,
  nextSeq: () => number,
) {
  const ws = ownWorkspace(world, args?.sectionId);
  const isPublished =
    ws.section.status === "published" || ws.section.status === "with_authority" || ws.section.status === "reviewed";
  if (!isPublished) throw refusal("not_allowed");
  if (world.desk.tender.status === "approved") throw refusal("refused");
  const contentBase64 = String(args?.contentBase64 ?? "");
  const sizeBytes = decodeBase64Length(contentBase64);
  const prev = ws.section.versions.at(-1);
  const nextVersionSeq = (prev?.seq ?? 0) + 1;
  const tag = (0x90 + nextSeq()).toString(16).padStart(2, "0").slice(-2);
  const versionId = hash(tag);
  const nextVersion = {
    version_id: versionId,
    seq: nextVersionSeq,
    author_key_id: world.session.key_id,
    parent_version_id: prev?.version_id ?? null,
    created_at: SAMPLE_NOW,
  };
  ws.section.versions = [...ws.section.versions, nextVersion];
  const deskSec = world.desk.sections.find((sec) => sec.section_id === ws.section.section_id);
  if (deskSec) deskSec.versions = [...ws.section.versions];
  const answer = world.desk.release?.sections.find((s) => s.section_id === ws.section.section_id);
  if (answer) answer.new_draft = true;
  world.drafts ??= {};
  world.drafts[versionId] = {
    content_base64: contentBase64.trim(),
    sha256: deterministicHashHex(contentBase64.trim()),
    size_bytes: sizeBytes,
  };
  return ws;
}

function handleDownloadSectionVersion(world: MemoryWorld, args: Record<string, unknown> | undefined): WireSectionDraft {
  const versionId = String(args?.versionId ?? "");
  let matchedSection: Section | undefined;
  let matchedVersion: Section["versions"][number] | undefined;
  for (const sec of world.desk.sections) {
    const found = sec.versions.find((v) => v.version_id === versionId);
    if (found) {
      matchedSection = sec;
      matchedVersion = found;
      break;
    }
  }
  if (!matchedSection || !matchedVersion) throw refusal("not_found");
  if (world.session.role === "department_lead" && matchedSection.owner_key_id !== world.session.key_id) {
    throw refusal("not_allowed");
  }
  const stored = world.drafts?.[versionId];
  if (!stored) throw refusal("not_found");
  return {
    tender_id: world.desk.tender.tender_id,
    section_id: matchedSection.section_id,
    department: matchedSection.department,
    version_id: matchedVersion.version_id,
    seq: matchedVersion.seq,
    created_at: matchedVersion.created_at,
    sha256: stored.sha256,
    size_bytes: stored.size_bytes,
    extension: "txt",
    content_base64: stored.content_base64,
  };
}

const isWorking = (world: MemoryWorld, keyId: string) =>
  world.desk.key_holders.some((holder) => holder.key_id === keyId && holder.status === "active");

/** The choices sent, refused as the core refuses them: a section twice, or someone with no PC. */
function ownersOf(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const sent = (args?.owners ?? []) as { department: Department; keyId: string }[];
  if (new Set(sent.map((row) => row.department)).size !== sent.length) throw refusal("invalid");
  if (!sent.every((row) => isWorking(world, row.keyId))) throw refusal("invalid");
  return new Map(sent.map((row) => [row.department, row.keyId]));
}

/** A new tender starts with the owners of the last one, and otherwise with whoever opens it. */
function startingOwners(world: MemoryWorld, chosen: Map<Department, string> = new Map()) {
  const last = world.session.current_tender_id === null ? [] : world.desk.sections;
  return DEPARTMENTS.map((department) => {
    const before = last.find((sec) => sec.department === department)?.owner_key_id;
    const kept = before !== undefined && isWorking(world, before) ? before : world.session.key_id;
    return { department, key_id: chosen.get(department) ?? kept };
  });
}

/** From the import on, only the Authority moves a section, and nobody does after submission. */
function maySetOwners(world: MemoryWorld): boolean {
  const { status } = world.desk.tender;
  if (status === "draft" || status === "open") return true;
  return (status === "with_authority" || status === "approved") && world.session.role === "authority";
}

function handleSectionOwners(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  const holders = world.desk.key_holders;
  const rows =
    args?.tenderId === null
      ? startingOwners(world)
      : world.desk.sections.map((sec) => ({ department: sec.department, key_id: sec.owner_key_id }));
  return {
    can_change: args?.tenderId === null || maySetOwners(world),
    owners: rows.map((row) => ({
      ...row,
      person: holders.find((holder) => holder.key_id === row.key_id)?.person ?? world.session.person,
      active: isWorking(world, row.key_id),
    })),
    people: holders
      .filter((holder) => holder.status === "active")
      .map(({ key_id, person, role }) => ({ key_id, person, role })),
  };
}

function handleSetSectionOwners(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role === "department_lead" || !maySetOwners(world)) throw refusal("not_allowed");
  for (const [department, keyId] of ownersOf(world, args)) {
    const section = world.desk.sections.find((sec) => sec.department === department);
    if (!section) throw refusal("not_found");
    section.owner_key_id = keyId;
  }
  recomputeWorldReadiness(world);
  return handleSectionOwners(world, args);
}

function handleCreateWorkpack(
  world: MemoryWorld,
  args: Record<string, unknown> | undefined,
  nextSeq: () => number,
): WireWorkpackSummary {
  if (world.session.role === "department_lead") throw refusal("not_allowed");
  const title = String(args?.title ?? "").trim();
  if (!title) throw refusal("invalid");
  const buyer = typeof args?.buyer === "string" && args.buyer.trim() ? args.buyer.trim() : null;
  const referenceNo = typeof args?.referenceNo === "string" && args.referenceNo.trim() ? args.referenceNo.trim() : null;
  const jurisdiction =
    typeof args?.jurisdiction === "string" && args.jurisdiction.trim() ? args.jurisdiction.trim() : null;
  const owners = startingOwners(world, ownersOf(world, args));
  const tag = (0x50 + nextSeq()).toString(16).padStart(2, "0").slice(-2);
  const summary: WireWorkpackSummary = {
    tender_id: hash(tag),
    title,
    buyer,
    reference_no: referenceNo,
    jurisdiction,
    status: "draft",
    critical: false,
    key_epoch: 1,
    published_sections: 0,
    total_sections: 5,
    published_versions: 0,
    my_departments: owners.filter((row) => row.key_id === world.session.key_id).map((row) => row.department),
    created_at: SAMPLE_NOW + nextSeq(),
  };
  world.extraWorkpacks ??= [];
  world.extraWorkpacks.unshift(summary);
  return summary;
}

function handleJoinWorkpack(world: MemoryWorld, args: Record<string, unknown> | undefined): WireWorkpackSummary {
  const tenderId = String(args?.tenderId ?? "");
  if (!/^[0-9a-f]{64}$/.test(tenderId)) throw refusal("invalid");
  if (tenderId === world.desk.tender.tender_id) {
    world.session.current_tender_id = tenderId;
    return primaryWorkpackSummary(world);
  }
  const existing = (world.extraWorkpacks ?? []).find((w) => w.tender_id === tenderId);
  if (existing) {
    world.session.current_tender_id = existing.tender_id;
    return existing;
  }
  throw refusal("not_found");
}

/** `chooseFiles` stands for the file selection. Without one, the user cancels each time. */
export function memoryCore(world: MemoryWorld, chooseFiles: () => Promise<File[]> = async () => []): MemoryCore {
  const chosen = new Map<number, File>();
  const calls: MemoryCore["calls"] = [];
  let seq = 1;
  const nextSeq = () => {
    seq += 1;
    return seq;
  };
  const replies: Record<string, (args?: Record<string, unknown>) => unknown> = {
    session: () => world.session,
    sync_status: () => world.sync,
    authority_desk: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return world.desk;
    },
    my_section: (args) => {
      checkTenderId(world, args);
      return ownWorkspace(world, args?.sectionId);
    },
    my_in_app_alerts: (args) => {
      checkTenderId(world, args);
      if (world.sectionAlerts) return world.sectionAlerts;
      const answered = ownSections(world).every((sec) => world.sections[sec.section_id]?.release?.review);
      return world.session.role === "department_lead" && !answered
        ? [
            {
              code: "N-11",
              detail: { kind: "review_release", tender_title: world.desk.tender.title },
              created_at: 1_801_476_000_000,
            },
          ]
        : [];
    },
    open_source: (args) => handleOpenSource(world, args),
    render_source_crop: (args) => handleRenderSourceCrop(world, args),
    this_pc: () => thisPc,
    pin_authority: () => {
      if (world.enrolment?.refusal) throw refusal(world.enrolment.refusal);
      delete world.enrolment;
      return null;
    },
    first_recovery_kit: () => {
      if (!world.enrolment) throw refusal("already_pinned");
      world.waitingKit = [...SAMPLE_KIT];
      return { code: SAMPLE_KIT_CODE, shares: world.waitingKit };
    },
    start_organisation: (args) => {
      if (!world.enrolment) throw refusal("already_pinned");
      const person = String(args?.person ?? "").trim();
      const typed = [String(args?.firstShare ?? ""), String(args?.secondShare ?? "")];
      if (person === "") throw refusal("invalid");
      checkWaitingKit(world, typed);
      delete world.enrolment;
      delete world.waitingKit;
      world.kitCode = SAMPLE_KIT_CODE;
      world.place = { kind: "private_folder", folder_name: null, reachable: true };
      world.directory = { ...directoryOf(world), devices: [authorityDevice(person)] };
      delete world.keyRing;
      world.session = {
        ...world.session,
        key_id: ids.key.authority,
        person,
        role: "authority",
        department: null,
        current_tender_id: null,
      };
      return null;
    },
    work_pack_place: () => placeOf(world),
    choose_work_pack_folder: () => {
      if (placeOf(world).kind === "hosted_api") throw refusal("not_allowed");
      const picked = world.pickedFolder === undefined ? "Bids share" : world.pickedFolder;
      if (picked === null) return null;
      world.place = { kind: "shared_folder", folder_name: picked, reachable: true };
      return world.place;
    },
    readiness_detail: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return world.readinessDetail;
    },
    final_polish: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return polishReply(world);
    },
    change_trace: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return traceReply(world);
    },
    decide_suggestion: (args) => {
      checkTenderId(world, args);
      return handleDecideSuggestion(world, args);
    },
    draft_suggestion: (args) => {
      checkTenderId(world, args);
      return handleDraftSuggestion(world, args, nextSeq);
    },
    take_back_suggestion: (args) => {
      checkTenderId(world, args);
      return handleTakeBackSuggestion(world, args);
    },
    release_bid: (args) => {
      checkTenderId(world, args);
      return handleReleaseBid(world);
    },
    review_release: (args) => {
      checkTenderId(world, args);
      return handleReviewRelease(world, args);
    },
    save_bid_pack: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      if (world.finalPolish.bid_pack === null) throw refusal("not_found");
      return { file_name: world.finalPolish.bid_pack.file_name };
    },
    alerts_delivery: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      const found = { ...world.alertsDelivery, sync_integrity: syncIntegrity(world) };
      if (world.session.role === "authority") return found;
      // Only the PC of the Authority sends, so any other PC has no attempt of its own, and shows no cancelled plan.
      const planned = world.alertsDelivery.schedule.filter((slot) => slot.status !== "cancelled");
      const schedule = planned.map((slot) => ({
        ...slot,
        status: "scheduled" as const,
        attempt_count: 0,
        standby_escalated: false,
        error_code: null,
      }));
      return { ...found, keeps_log: false, schedule, deliveries: [] };
    },
    notification_settings: () => ({
      ...world.notificationSettings,
      bid_manager: world.notificationSettings.bid_manager ?? world.session.role === "bid_manager",
    }),
    save_notification_settings: (args) => {
      const timeZone = String(args?.timeZone ?? "").trim();
      if (!timeZone) throw refusal("invalid");
      const email = typeof args?.email === "string" && args.email.trim() ? args.email.trim() : null;
      if (email && !email.includes("@")) throw refusal("invalid");
      world.notificationSettings = {
        email,
        push_endpoint:
          typeof args?.pushEndpoint === "string" && args.pushEndpoint.trim() ? args.pushEndpoint.trim() : null,
        sms_number: typeof args?.smsNumber === "string" && args.smsNumber.trim() ? args.smsNumber.trim() : null,
        time_zone: timeZone,
        bid_manager: Boolean(args?.bidManager),
      };
      return world.notificationSettings;
    },
    pilot_metrics: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return pilotMetricsReply(world);
    },
    heritage_search: (args) => {
      checkTenderId(world, args);
      return handleHeritageSearch(world, args);
    },
    offered_passages: (args) => {
      checkTenderId(world, args);
      return offersReply(world);
    },
    offer_passage: (args) => {
      checkTenderId(world, args);
      return handleOfferPassage(world, args, nextSeq);
    },
    withdraw_offer: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "bid_manager") throw refusal("not_allowed");
      const isIt = (offer: { offer_id: string }) => offer.offer_id === args?.offerId;
      world.withdrawnOffers = [...(world.offers ?? []).filter(isIt), ...(world.withdrawnOffers ?? [])];
      world.offers = world.offers?.filter((offer) => !isIt(offer)) ?? [];
      return offersReply(world);
    },
    update_requirement_status: (args) => {
      checkTenderId(world, args);
      return handleUpdateStatus(world, args);
    },
    attach_evidence: (args) => {
      checkTenderId(world, args);
      return handleAttachEvidence(world, args, nextSeq);
    },
    request_missing_item: (args) => {
      checkTenderId(world, args);
      return handleRequestMissingItem(world, args);
    },
    waive_missing_item: (args) => {
      checkTenderId(world, args);
      return handleWaiveMissingItem(world, args);
    },
    move_requirement: (args) => {
      checkTenderId(world, args);
      return handleMoveRequirement(world, args);
    },
    set_milestone: (args) => {
      checkTenderId(world, args);
      return handleSetMilestone(world, args, nextSeq);
    },
    log_missing_item: (args) => {
      checkTenderId(world, args);
      return handleLogMissingItem(world, args, nextSeq);
    },
    set_section_publishable: (args) => {
      checkTenderId(world, args);
      return handlePublishable(world, args);
    },
    operations_overview: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return syncOperationsSnapshot(world);
    },
    confirm_or_change_deadline: (args) => {
      checkTenderId(world, args);
      return handleConfirmOrChangeDeadline(world, args);
    },
    interrogate_tender: (args) => {
      checkTenderId(world, args);
      return handleInterrogateTender(world, args);
    },
    export_calendar_ics: (args) => {
      checkTenderId(world, args);
      const dl = world.desk.tender.confirmed?.deadline;
      const dt = dl
        ? new Date(dl.at)
            .toISOString()
            .replace(/[-:]/g, "")
            .replace(/\.\d{3}Z$/, "Z")
        : "20270310T150000Z";
      return [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//KotevIQ//Tender Schedule//EN",
        "BEGIN:VEVENT",
        `UID:${world.desk.tender.tender_id}@koteviq.local`,
        `DTSTART:${dt}`,
        `SUMMARY:${world.desk.tender.title}`,
        "BEGIN:VALARM",
        "TRIGGER:-PT24H",
        "ACTION:DISPLAY",
        "DESCRIPTION:Tender submission in 24 hours",
        "END:VALARM",
        "END:VEVENT",
        "END:VCALENDAR",
      ].join("\r\n");
    },
    export_audit_log: () =>
      JSON.stringify(
        {
          report: {
            format_version: 1,
            device_id: id(90),
            exported_at: SAMPLE_NOW,
            chain_head: hash("aa"),
            records: [],
          },
          signature: "sample-ed25519-signature",
        },
        null,
        2,
      ),
    heritage_folders: () => world.heritageFolders,
    save_heritage_folder: (args) => {
      const allow = Boolean(args?.allow);
      const displayName = "Chosen folder";
      const existing = world.heritageFolders.scopes.find((f) => f.display_name === displayName);
      if (existing) {
        existing.rule = allow ? "allow" : "exclude";
        existing.updated_at = SAMPLE_NOW;
      } else {
        world.heritageFolders.scopes.push({
          scope_id: `scope-${nextSeq()}`,
          display_name: displayName,
          rule: allow ? "allow" : "exclude",
          updated_at: SAMPLE_NOW,
        });
      }
      return world.heritageFolders.scopes;
    },
    remove_heritage_folder: (args) => {
      const kept = world.heritageFolders.scopes.filter((scope) => scope.scope_id !== args?.scopeId);
      if (kept.length === world.heritageFolders.scopes.length) throw refusal("not_found");
      world.heritageFolders.scopes = kept;
      return kept;
    },
    run_heritage_index: () => {
      const allowedCount = world.heritageFolders.scopes.filter((f) => f.rule === "allow").length;
      const summary = {
        files_scanned: allowedCount * 6,
        files_indexed: allowedCount * 2,
        files_skipped_unchanged: allowedCount * 3,
        files_skipped_private: allowedCount,
        files_locked: 0,
        files_failed: 0,
        chunks_written: allowedCount * 14,
      };
      world.operations.in_app_alerts.unshift({
        code: "N-15",
        detail: { kind: "indexing_finished", files_indexed: summary.files_indexed, files_locked: 0 },
        created_at: SAMPLE_NOW,
      });
      return summary;
    },
    record_outcome: (args) => {
      checkTenderId(world, args);
      return handleRecordOutcome(world, args);
    },
    toggle_critical_flag: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      world.desk.tender.critical = Boolean(args?.critical);
      world.alertsDelivery.critical = world.desk.tender.critical;
      return syncOperationsSnapshot(world);
    },
    app_lock_action: (args) => handleAppLockAction(world, args),
    choose_tender_files: async () => {
      const files = await chooseFiles();
      refuseWhenLocked(world);
      // As in the core, a new choice ends the one before it, and a cancelled dialog changes nothing.
      if (files.length > 0) chosen.clear();
      return files.map((file) => {
        const fileNo = nextSeq();
        chosen.set(fileNo, file);
        return { file_no: fileNo, file_name: file.name };
      });
    },
    ingest_tender_file: (args) => {
      checkTenderId(world, args);
      const amends = args?.amends == null ? null : String(args.amends);
      if (amends !== null && !/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(amends)) throw refusal("invalid");
      const file = chosen.get(Number(args?.fileNo));
      chosen.delete(Number(args?.fileNo));
      return handleIngestFile(world, file, amends, nextSeq);
    },
    set_bid_rules: (args) => {
      checkTenderId(world, args);
      return handleSetBidRules(world, args);
    },
    rule_on_gate: (args) => {
      checkTenderId(world, args);
      return handleRuleOnGate(world, args);
    },
    rule_on_counting: (args) => {
      checkTenderId(world, args);
      return handleRuleOnCounting(world, args);
    },
    raise_doubt: (args) => {
      checkTenderId(world, args);
      return handleRaiseDoubt(world, args, nextSeq);
    },
    settle_doubt: (args) => {
      checkTenderId(world, args);
      return handleSettleDoubt(world, args, nextSeq);
    },
    override_requirement: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const reqId = String(args?.reqId ?? "");
      const status = String(args?.status ?? "") as RequirementStatus;
      const reason = String(args?.reason ?? "").trim();
      const target = world.desk.requirements.find((q) => q.req_id === reqId);
      if (!target || !reason) throw refusal("invalid");
      const what = { kind: "status_set" as const, from: target.status, to: status };
      recordChange(world, { reqId, what, reason, at: SAMPLE_NOW });
      target.status = status;
      target.override_reason = reason;
      recomputeWorldReadiness(world);
      return syncOperationsSnapshot(world);
    },
    allow_reuse: (args) => handleAllowReuse(world, args),
    rate_heritage_match: (args) => {
      checkTenderId(world, args);
      return handleRateHeritageMatch(world, args);
    },
    save_blind_pack: (args) => {
      checkTenderId(world, args);
      return handleSaveBlindPack(world, args);
    },
    read_blind_sheet: (args) => {
      checkTenderId(world, args);
      return handleReadBlindSheet(world);
    },
    import_eval_report: (args) => {
      checkTenderId(world, args);
      return handleImportEvalReport(world, args);
    },
    export_analytics_bundle: (args) => {
      checkTenderId(world, args);
      return handleExportAnalyticsBundle(world, args);
    },
    mode_b_status: () => ({
      ...world.modeB,
      external_send_count: world.operations.external_send_count,
    }),
    configure_mode_b: (args) => handleConfigureModeB(world, args),
    preview_online_draft: (args) => {
      checkTenderId(world, args);
      return handlePreviewOnlineDraft(world, args);
    },
    generate_online_draft: (args) => {
      checkTenderId(world, args);
      return handleGenerateOnlineDraft(world, args, nextSeq);
    },
    list_workpacks: () => handleListWorkpacks(world),
    sync_workpack: () => handleSyncWorkpack(world),
    publish_section_version: (args) => {
      checkTenderId(world, args);
      return handlePublishSectionVersion(world, args, nextSeq);
    },
    download_section_version: (args) => {
      checkTenderId(world, args);
      return handleDownloadSectionVersion(world, args);
    },
    create_workpack: (args) => handleCreateWorkpack(world, args, nextSeq),
    section_owners: (args) => {
      if (args?.tenderId !== null) checkTenderId(world, args);
      return handleSectionOwners(world, args);
    },
    set_section_owners: (args) => {
      checkTenderId(world, args);
      return handleSetSectionOwners(world, args);
    },
    join_workpack: (args) => handleJoinWorkpack(world, args),
    recover_keys: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      return { epochs: [1], refused_count: 0 };
    },
    next_recovery_kit: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      world.waitingKit = [...SAMPLE_KIT];
      return { code: SAMPLE_KIT_CODE, shares: world.waitingKit };
    },
    change_recovery_kit: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const typed = [String(args?.firstShare ?? ""), String(args?.secondShare ?? "")];
      // The sheets of the kit in force, typed again: the change took effect and only its answer was lost.
      const inForce: readonly string[] = world.kitCode === SAMPLE_KIT_CODE ? SAMPLE_KIT : [];
      const changedAlready = typed[0] !== typed[1] && typed.every((share) => inForce.includes(share));
      if (world.waitingKit || !changedAlready) checkWaitingKit(world, typed);
      delete world.waitingKit;
      world.kitCode = SAMPLE_KIT_CODE;
      return kitInForce(world);
    },
    rewrite_recovery_grants: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return kitInForce(world);
    },
    take_over_proposal: (args) => {
      checkTenderId(world, args);
      return {
        keep_code: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
        removed: typeof args?.lost === "string" ? [args.lost] : [],
        review: world.takeOverReview ?? [],
      };
    },
    take_over: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      return { event_id: hash("ce") };
    },
    rotate_key: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      if (!Array.isArray(args?.removed) || args.removed.some((id) => typeof id !== "string" || id.length === 0)) {
        throw refusal("invalid");
      }
      return { event_id: hash("ce") };
    },
    hand_over: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      if (String(args?.newCode ?? "").length < 32) throw refusal("code_mistyped");
      return { event_id: hash("ce") };
    },
    request_early_shred: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      // C-15: the outcome of the tender comes first.
      if (world.desk.tender.status !== "closed") throw refusal("refused");
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      return { event_id: hash("ce") };
    },
    reanchor: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      return { event_id: hash("ce") };
    },
    directory_view: () => {
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return directoryOf(world);
    },
    add_directory_device: (args) => handleAddDirectoryDevice(world, args),
    mark_directory_inactive: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const deviceId = String(args?.deviceId ?? "");
      const listed = directoryOf(world);
      const row = listed.devices.find((entry) => entry.device_id === deviceId);
      if (!row) throw refusal("invalid");
      if (row.role === "authority") throw refusal("not_allowed");
      row.status = "inactive";
      listed.serial += 1;
      world.directory = listed;
      return listed;
    },
    sign_directory: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const listed = directoryOf(world);
      listed.serial += 1;
      world.directory = listed;
      return { serial: listed.serial, signed: [123, 34, 118, 34, 58, 49, 125] };
    },
    deliver_keys: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return true;
    },
    confirm_repin: () => {
      if (world.enrolment?.refusal) throw refusal(world.enrolment.refusal);
      return null;
    },
    wipe_heritage_index: () => {
      world.heritageWiped = true;
      for (const item of world.finalPolish.suggestions) {
        // What a Bid Manager offered comes from no file on this PC.
        item.sources = item.sources.map((source) =>
          source.offered_by === null
            ? { ...source, title: source.source_ref, passage: null, ownership: source.ownership && "unknown" }
            : source,
        );
        restate(world, item);
      }
      wipeTracedSources(world);
      return true;
    },
    pinned_authority_code: () => directoryOf(world).authority_code,
    key_ring_view: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return keyRingOf(world);
    },
    revoke_key: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const keyId = String(args?.keyId ?? "");
      const ring = keyRingOf(world);
      const holder = ring.holders.find((row) => row.key_id === keyId);
      if (!holder) throw refusal("invalid");
      if (holder.role === "authority") throw refusal("not_allowed");
      const removed = holder.device_id;
      holder.status = "revoked";
      holder.device_id = null;
      if (removed) {
        const listed = directoryOf(world);
        const device = listed.devices.find((row) => row.device_id === removed);
        if (device) device.status = "inactive";
      }
      return { key_id: keyId, removed_device: removed };
    },
    reassign_key: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const keyId = String(args?.keyId ?? "");
      const successor = String(args?.successor ?? "").trim();
      if (!successor) throw refusal("invalid");
      const ring = keyRingOf(world);
      const holder = ring.holders.find((row) => row.key_id === keyId);
      if (!holder) throw refusal("invalid");
      if (holder.role === "authority") throw refusal("not_allowed");
      const removed = holder.device_id;
      holder.person = successor;
      holder.status = "issued";
      holder.device_id = null;
      if (removed) {
        const listed = directoryOf(world);
        const device = listed.devices.find((row) => row.device_id === removed);
        if (device) device.status = "inactive";
      }
      return { key_id: keyId, removed_device: removed };
    },
    rename_key: (args) => handleRenameKey(world, args),
    install_licence_file: () => {
      const picked = world.pickedLicence === undefined ? sampleLicence("current") : world.pickedLicence;
      if (typeof picked === "string") throw refusal(picked);
      if (picked !== null) world.licence = picked;
      return picked;
    },
    licence: () => world.licence ?? sampleLicence("not_installed"),
    check_for_update: () => {
      const offer = world.update ?? { state: "no_server", current_version: "0.1.0", version: null };
      if (typeof offer === "string") throw refusal(offer);
      return offer;
    },
    install_update: (args) => {
      if (world.updateRefusal) throw refusal(world.updateRefusal);
      const version = String(args?.version);
      world.update = { state: "installed", current_version: "0.1.0", version };
      return world.update;
    },
    diagnostic_log: () => ({
      app_version: "0.1.0",
      os: "windows",
      lines: world.diagnosticLines ?? ["2027-02-01T08:00:00Z started 0.1.0 on windows"],
    }),
    replace_authority_pc: (args) => {
      const first = String(args?.firstShare ?? "");
      const second = String(args?.secondShare ?? "");
      if (first.length < 8 || second.length < 8) throw refusal("code_mistyped");
      delete world.enrolment;
      world.session = { ...world.session, role: "authority", person: "Ngozi Eze" };
      return { serial: 2, signed: [123, 34, 118, 34, 58, 49, 125] };
    },
    destroy_local_data: (args) => {
      if (String(args?.confirm ?? "") !== "DESTROY") throw refusal("invalid");
      if (world.sync.unsent > Number(args?.told)) throw refusal("conflict");
      world.heritageWiped = true;
      world.destroyed = true;
      return true;
    },
    sms_enabled: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return { enabled: world.smsEnabled ?? false };
    },
    set_sms_enabled: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      if (typeof args?.enabled !== "boolean") throw refusal("invalid");
      world.smsEnabled = args.enabled;
      return { enabled: world.smsEnabled };
    },
    standby_pc: () => ({ device_id: world.standbyDeviceId ?? null }),
    set_standby_pc: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const deviceId = args?.deviceId ?? null;
      if (deviceId !== null && typeof deviceId !== "string") throw refusal("invalid");
      if (typeof deviceId === "string") {
        const listed = directoryOf(world).devices.find((row) => row.device_id === deviceId);
        if (listed?.status !== "active" || listed.role === "authority") throw refusal("refused");
      }
      world.standbyDeviceId = deviceId;
      return { device_id: world.standbyDeviceId };
    },
    notification_routes: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return routesOf(world);
    },
    save_notification_routes: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const current = routesOf(world);
      const routes =
        args?.routes !== null && typeof args?.routes === "object" ? (args.routes as Record<string, unknown>) : {};
      const port = routes.smtpPort;
      const nextSmsUrl = optionalText(routes.smsUrl);
      const nextSmsUser = optionalText(routes.smsUser);
      const nextSmsPass = optionalText(routes.smsPass);
      const nextModemPort = optionalText(routes.modemPort);
      const smsChanged =
        nextSmsUrl !== current.sms_url ||
        nextSmsUser !== current.sms_user ||
        nextModemPort !== current.modem_port ||
        Boolean(nextSmsPass);
      world.notificationRoutes = {
        smtp_host: optionalText(routes.smtpHost),
        smtp_port: typeof port === "number" ? port : null,
        smtp_user: optionalText(routes.smtpUser),
        smtp_from: optionalText(routes.smtpFrom),
        smtp_password_set: current.smtp_password_set || Boolean(optionalText(routes.smtpPass)),
        ntfy_url: optionalText(routes.ntfyUrl),
        ntfy_token_set: current.ntfy_token_set || Boolean(optionalText(routes.ntfyToken)),
        sms_url: nextSmsUrl,
        sms_user: nextSmsUser,
        sms_password_set: current.sms_password_set || Boolean(nextSmsPass),
        modem_port: nextModemPort,
        sms_order: parseSmsOrder(routes.smsOrder, current.sms_order),
        sms_health: smsChanged
          ? {
              checked_at: null,
              android_gateway: "unconfigured",
              modem: "unconfigured",
              modem_signal: null,
            }
          : current.sms_health,
      };
      return world.notificationRoutes;
    },
    test_notification_route: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const channel = String(args?.channel ?? "");
      if (channel !== "email" && channel !== "push" && channel !== "sms") throw refusal("invalid");
      const routes = routesOf(world);
      if (channel === "email" && !routes.smtp_host) throw refusal("refused");
      if (channel === "push" && !routes.ntfy_url) throw refusal("refused");
      if (channel === "sms" && !routes.sms_url && !routes.modem_port) throw refusal("refused");
      return true;
    },
    check_sms_health: () => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const routes = routesOf(world);
      const smsHealth: WireSmsHealth = {
        checked_at: SAMPLE_NOW,
        android_gateway: routes.sms_url && routes.sms_user && routes.sms_password_set ? "ok" : "unconfigured",
        modem: routes.modem_port ? "ok" : "unconfigured",
        modem_signal: routes.modem_port ? 18 : null,
      };
      routes.sms_health = smsHealth;
      return smsHealth;
    },
    with_authority_visible: () => ({ visible: world.gaps?.withAuthorityVisible ?? true }),
    set_with_authority_visible: (args) => {
      if (world.session.role !== "authority") throw refusal("not_allowed");
      world.gaps = {
        withAuthorityVisible: Boolean(args?.visible),
        proven: world.gaps?.proven ?? [],
        archive: world.gaps?.archive ?? [],
      };
      return { visible: world.gaps.withAuthorityVisible };
    },
    organisation_names: () => bothLists(world),
    set_organisation_names: (args) => handleSetOrganisationNames(world, args),
    draft_win_themes: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      const source = "ISO 14001 certificate is on file for this yard.";
      return { summary: source, themes: [source], sources: [source], unread: [] };
    },
    layout_check: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return layoutReply(world.library, world.desk.tender.jurisdiction, world.session.role === "authority");
    },
    installed_library: () => libraryReply(world.library, world.libraryNotice ?? null),
    install_library_file: () => {
      world.library = SAMPLE_LIBRARY;
      return libraryReply(world.library, world.libraryNotice ?? null);
    },
    check_library_update: () => {
      if (world.libraryCheckFails) throw refusal("unavailable");
      return libraryReply(world.library, world.libraryNotice ?? null);
    },
    search_mail_archive: (args) => {
      const query = String(args?.query ?? "").trim();
      if (query.length === 0) throw refusal("invalid");
      return [{ subject: "Pipeline IT clarifications", excerpt: `Please confirm the ${query} annex.` }];
    },
    submission_quality: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return sampleQuality(world.desk);
    },
    winning_history: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return sampleWinningHistory(world.operations.success_log, world.desk.tender.buyer);
    },
    add_past_tender: (args) => handleAddPastTender(world, args),
    proven_set: () => ({ items: world.gaps?.proven ?? [] }),
    save_proven_set_item: (args) => {
      const fileName = String(args?.fileName ?? "").trim();
      const note = String(args?.note ?? "");
      if (fileName.length === 0 || fileName.includes("/") || fileName.includes("\\")) throw refusal("invalid");
      const proven = [
        ...(world.gaps?.proven ?? []).filter((item) => item.file_name !== fileName),
        { file_name: fileName, note },
      ];
      world.gaps = {
        withAuthorityVisible: world.gaps?.withAuthorityVisible ?? true,
        proven,
        archive: world.gaps?.archive ?? [],
      };
      return { items: proven };
    },
    hand_over_proven_set: () => {
      const items = world.gaps?.proven ?? [];
      if (items.length === 0) throw refusal("not_found");
      world.gaps = {
        withAuthorityVisible: world.gaps?.withAuthorityVisible ?? true,
        proven: items,
        archive: [{ person: world.session.person, handed_at: SAMPLE_NOW, items }, ...(world.gaps?.archive ?? [])],
      };
      return { items };
    },
    proven_set_archive: () => world.gaps?.archive ?? [],
  };
  const transport: Transport = async (command, args) => {
    calls.push({ command, args });
    const reply = replies[command];
    if (!reply) throw new Error(`unknown command ${command}`);
    const forgetWhenLocked = () => {
      if (world.operations.app_lock.locked) chosen.clear();
    };
    forgetWhenLocked();
    if (command !== "app_lock_action") refuseWhenLocked(world);
    if (world.enrolment && NEEDS_ENROLMENT.has(command)) throw refusal("not_enrolled");
    // The lock can also come while the command runs.
    return structuredClone(await Promise.resolve(reply(args)).finally(forgetWhenLocked));
  };
  return { transport, calls };
}
