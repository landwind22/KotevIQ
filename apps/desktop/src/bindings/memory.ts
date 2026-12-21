// An in-memory core for tests and `pnpm dev`. It answers the same commands as the Rust core
// with wire-shaped JSON, so every reply still goes through the Zod contract in api.ts.
// The tender, people and organisations below are fictional.
import type { z } from "zod";
import type { Transport } from "./api";
import {
  buildSourcePage,
  sampleAlertsDelivery,
  sampleDocuments,
  sampleFinalPolish,
  sampleHeritageCorpus,
  sampleMaterialByDept,
  samplePilotMetrics,
  sampleReadinessDetail,
} from "./sample-data";
import type {
  AlertsDelivery,
  AuthorityDesk,
  Department,
  ErrorCode,
  EvidenceForm,
  FinalPolish,
  HeritageSearch,
  ModeBStatus,
  OnlineDraftReason,
  OperationsOverview,
  PilotMetrics,
  ReadinessDetail,
  RequirementStatus,
  SectionDraft,
  SectionWorkspace,
  Session,
  SyncStatus,
  TenderOutcome,
  ThisPc,
  WorkpackSummary,
} from "./schema";

type WireSession = z.input<typeof Session>;
type WireSync = z.input<typeof SyncStatus>;
type WireDesk = z.input<typeof AuthorityDesk>;
type WireSection = z.input<typeof SectionWorkspace>;
type WireReadinessDetail = z.input<typeof ReadinessDetail>;
type WireFinalPolish = z.input<typeof FinalPolish>;
type WireAlertsDelivery = z.input<typeof AlertsDelivery>;
type WirePilotMetrics = z.input<typeof PilotMetrics>;
type WireOperations = z.input<typeof OperationsOverview>;
type WireModeBStatus = z.input<typeof ModeBStatus>;
type WireWorkpackSummary = z.input<typeof WorkpackSummary>;
type WireSectionDraft = z.input<typeof SectionDraft>;
type WireHeritageHit = z.input<typeof HeritageSearch>["hits"][number];
type WireRequirement = WireDesk["requirements"][number];
type WireSectionReadiness = WireDesk["readiness"]["sections"][number];
type WireLine = WireSectionReadiness["lines"][number];

export interface MemoryWorld {
  session: WireSession;
  sync: WireSync;
  desk: WireDesk;
  /** Keyed by the session's key ID: the core answers `my_section` for the signed-in key only. */
  sections: Record<string, WireSection>;
  readinessDetail: WireReadinessDetail;
  finalPolish: WireFinalPolish;
  alertsDelivery: WireAlertsDelivery;
  pilotMetrics: WirePilotMetrics;
  operations: WireOperations;
  modeB: WireModeBStatus;
  pendingModeBPreview?: {
    reqId: string;
    reason: OnlineDraftReason;
    redactedExcerpt: string;
    excerptHash: string;
    redactions: number;
  } | null;
  appLockPasscode: string | null;
  heritageCorpus: Record<Department, WireHeritageHit[]>;
  /** Tender-zone calendar day used when evaluating evidence expiry during interactive updates. */
  today: string;
  enrolment?: { refusal: ErrorCode | null };
  /** Published section draft payloads held in the encrypted store, keyed by version_id. */
  drafts?: Record<string, { content_base64: string; sha256: string; size_bytes: number }>;
  /** Additional Work Packs created or joined during this session. */
  extraWorkpacks?: WireWorkpackSummary[];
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

function line(
  reqId: string,
  weight: number,
  score: WireLine["score"],
  reason: WireLine["reason"],
  blocks = false,
): WireLine {
  return { req_id: reqId, weight, score, reason, blocks_gate: blocks };
}

function bandForBp(bp: number, thresholds: { go_bp: number; intermediate_bp: number }) {
  if (bp >= thresholds.go_bp) return "go" as const;
  return bp >= thresholds.intermediate_bp ? ("intermediate" as const) : ("no_go" as const);
}

function hasValidEvidence(requirement: WireRequirement, today: string): boolean {
  return requirement.evidence.some((e) => e.expires_on === null || e.expires_on >= today);
}

function scoreLineFor(requirement: WireRequirement, today: string): WireLine {
  if (requirement.status === "met") {
    if (requirement.override_reason) {
      return line(requirement.req_id, requirement.weight, "full", "met_by_authority_reason", false);
    }
    if (hasValidEvidence(requirement, today)) {
      return line(requirement.req_id, requirement.weight, "full", "met_with_evidence", false);
    }
    const reason = requirement.evidence.length > 0 ? "met_but_evidence_expired" : "met_without_evidence";
    return line(requirement.req_id, requirement.weight, "zero", reason, requirement.pass_fail);
  }
  if (requirement.status === "partly_met") {
    return line(requirement.req_id, requirement.weight, "half", "partly_met", requirement.pass_fail);
  }
  const reason: WireLine["reason"] =
    requirement.status === "not_met"
      ? "not_met"
      : requirement.status === "not_found"
        ? "not_found"
        : "not_answered_yet";
  return line(requirement.req_id, requirement.weight, "zero", reason, requirement.pass_fail);
}

function halfPoints(score: WireLine["score"]): number {
  return score === "full" ? 2 : score === "half" ? 1 : 0;
}

/** Recomputes Compliance Rail readiness across every section (mirrors kotev_readiness::Rail). */
export function recomputeWorldReadiness(world: MemoryWorld): void {
  const { thresholds } = world.desk.readiness;
  let totalEarned = 0;
  let totalPossible = 0;
  let totalGates = 0;

  world.desk.readiness.sections = world.desk.sections.map((sec) => {
    const liveReqs = world.desk.requirements.filter(
      (q) => q.section_id === sec.section_id && q.superseded === null && (q.mandatory || q.pass_fail),
    );
    const lines = liveReqs.map((q) => scoreLineFor(q, world.today));
    let possible = 0;
    let earned = 0;
    for (let i = 0; i < liveReqs.length; i += 1) {
      const q = liveReqs[i];
      const l = lines[i];
      if (q?.mandatory && l) {
        possible += l.weight * 2;
        earned += l.weight * halfPoints(l.score);
      }
    }
    const gateOpen = lines.filter((l) => l.blocks_gate).length;
    totalEarned += earned;
    totalPossible += possible;
    totalGates += gateOpen;
    const basisPoints = possible === 0 ? null : Math.floor((earned * 10_000) / possible);
    const band = basisPoints === null ? null : bandForBp(basisPoints, thresholds);
    const sectionReadiness: WireSectionReadiness = {
      section_id: sec.section_id,
      basis_points: basisPoints,
      band,
      gate_open: gateOpen,
      lines,
    };
    const ws = world.sections[sec.owner_key_id];
    if (ws) {
      ws.section = { ...sec };
      ws.readiness = structuredClone(sectionReadiness);
      ws.requirements = world.desk.requirements.filter(
        (q) => q.section_id === sec.section_id || q.shared_with.includes(sec.section_id),
      );
    }
    return sectionReadiness;
  });

  const overallBp = totalPossible === 0 ? null : Math.floor((totalEarned * 10_000) / totalPossible);
  world.desk.readiness.basis_points = overallBp;
  world.desk.readiness.band = overallBp === null ? null : bandForBp(overallBp, thresholds);
  world.desk.readiness.blocked = totalGates > 0;
  world.finalPolish.blocked = totalGates > 0;
  world.finalPolish.open_gates = totalGates;
  world.finalPolish.overall_basis_points = overallBp;
  world.finalPolish.overall_band = world.desk.readiness.band;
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
    due_date: null,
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
  "QA/QC Section Draft v1 — ISO 9001:2015 Quality Plan & API 1104 Mainline Welding WPS/PQR Schedule.";
const SAMPLE_CORE_V1_TEXT =
  "Core Technical Draft v1 — 24-inch Coastal Pipeline Route Survey, Geotechnical Method, and Hydrotest Procedure.";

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
  const thresholds = { go_bp: 9900, intermediate_bp: 6000 };
  const desk: WireDesk = {
    tender: theTender,
    readiness: {
      basis_points: null,
      band: null,
      blocked: false,
      computed_at: ms("2027-02-26T08:55:00Z"),
      thresholds,
      sections: [],
    },
    sections: allSections,
    requirements: reqs,
    missing_items: [
      missing(1, r.iso45001, k.hse, "Renewed ISO 45001 certificate", {
        status: "requested",
        due_date: "2027-03-03",
        required_format: "PDF scan of the original",
      }),
      missing(2, r.ncdmbPlan, k.legal, "Nigerian Content Plan with the regulator's approval letter", {
        due_date: "2027-03-05",
      }),
      missing(3, r.ltiStats, k.hse, "Signed LTI statistics for 2022 to 2026", { due_date: "2027-03-01" }),
      missing(4, r.weldingItp, k.qaqc, "Approved revision of the welding ITP"),
      missing(5, r.taxClearance, k.finance, "Tax clearance certificates 2024 to 2026", { due_date: "2027-03-06" }),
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
  };

  const sections: Record<string, WireSection> = {};
  for (const sec of allSections) {
    sections[sec.owner_key_id] = {
      tender: theTender,
      section: sec,
      readiness: { section_id: sec.section_id, basis_points: null, band: null, gate_open: 0, lines: [] },
      thresholds,
      requirements: reqs.filter((q) => q.section_id === sec.section_id),
      documents: docs,
      material: materialByDept[sec.department],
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
    sync: { last_synced_at: ms("2027-02-26T08:52:00Z"), online: true, last_pass: null },
    desk,
    sections,
    readinessDetail: sampleReadinessDetail(ids, created),
    finalPolish: sampleFinalPolish(ids, theTender.title),
    alertsDelivery: sampleAlertsDelivery(ids, theTender.title),
    pilotMetrics: samplePilotMetrics(),
    operations: {
      tender_id: ids.tender,
      tender_title: theTender.title,
      critical: theTender.critical,
      deadline_confirmed: theTender.confirmed !== null,
      disk_encryption: { encrypted: true, method: "LUKS/dm-crypt", enforced: false },
      app_lock: { configured: false, locked: false, timeout_minutes: 15 },
      activation_challenge: "KOTEV-7H29-8P4M-9X1Q-4T8N-2B6R-5C3W-1D9J-6F4K-3L7P-8M2S-9V5Z",
      audit_chain_valid: true,
      audit_records_verified: 42,
      external_send_count: 0,
      heritage_scopes: [
        { scope_id: "scope-epc", display_name: "2024-2026-EPC", rule: "allow", updated_at: created },
        { scope_id: "scope-personal", display_name: "Personal", rule: "exclude", updated_at: created },
      ],
      locked_files: [],
      in_app_alerts: [
        {
          code: "N-02",
          summary: `Submission deadline confirmed for ${theTender.title}`,
          created_at: ms("2027-02-03T10:00:00Z"),
        },
        {
          code: "N-15",
          summary: "Local indexing finished: 14 files indexed, 0 locked",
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
      ],
    },
    appLockPasscode: null,
    modeB: {
      readiness: "unconfigured",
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
  "readiness_detail",
  "final_polish",
  "decide_suggestion",
  "release_bid",
  "alerts_delivery",
  "pilot_metrics",
  "heritage_search",
  "update_requirement_status",
  "attach_evidence",
  "log_missing_item",
  "set_section_publishable",
  "operations_overview",
  "confirm_or_change_deadline",
  "interrogate_tender",
  "export_calendar_ics",
  "export_audit_log",
  "save_heritage_folder",
  "run_heritage_index",
  "record_outcome",
  "toggle_critical_flag",
  "ingest_document_text",
  "override_requirement",
  "rate_heritage_match",
  "import_evaluator_scorecards",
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
  "join_workpack",
]);
const refusal = (code: ErrorCode) => ({ code, message: `The core refused: ${code}` });

export interface MemoryCore {
  transport: Transport;
  /** Every command the interface sent, in order, so tests can assert what reached the core. */
  calls: { command: string; args: Record<string, unknown> | undefined }[];
}

function ownWorkspace(world: MemoryWorld): WireSection {
  const ws = world.sections[world.session.key_id];
  if (!ws) throw refusal("not_found");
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
    const ws = ownWorkspace(world);
    const cited = ws.requirements.some((q) => q.doc_id === docId && q.page === page);
    if (!cited) throw refusal("not_allowed");
    return buildSourcePage(doc, page, ws.requirements);
  }
  return buildSourcePage(doc, page, world.desk.requirements);
}

function handleDecideSuggestion(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const suggestionId = String(args?.suggestionId ?? "");
  const accepted = Boolean(args?.accepted);
  const item = world.finalPolish.suggestions.find((sg) => sg.suggestion_id === suggestionId);
  if (!item) throw refusal("not_found");
  if (item.decided !== null || item.state === "released") throw refusal("refused");
  if (accepted) {
    const checksOk =
      item.checks?.freshness && item.checks.confidentiality && item.checks.consistency && item.checks.coverage;
    if (item.sources.length === 0 || !checksOk) throw refusal("refused");
  }
  item.state = accepted ? "accepted" : "rejected";
  item.decided = { accepted, by_person: world.session.person, at: SAMPLE_NOW };
  return world.finalPolish;
}

function handleReleaseBid(world: MemoryWorld) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  if (world.finalPolish.open_gates > 0 || world.finalPolish.blocked) throw refusal("refused");
  world.desk.tender.status = "approved";
  world.finalPolish.tender_status = "approved";
  for (const item of world.finalPolish.suggestions) {
    if (item.state === "accepted") item.state = "released";
  }
  return world.finalPolish;
}

function handleHeritageSearch(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const ws = ownWorkspace(world);
  const rawQuery = String(args?.query ?? "").trim();
  const corpus = world.heritageCorpus[ws.section.department] ?? [];
  const terms = rawQuery
    .toLowerCase()
    .split(/\s+/)
    .filter((t) => t.length > 0);
  const hits =
    terms.length === 0
      ? corpus
      : corpus.filter((hit) => {
          const hay = `${hit.title} ${hit.excerpt} ${hit.source ?? ""} ${hit.jurisdiction ?? ""}`.toLowerCase();
          return terms.some((term) => hay.includes(term));
        });
  return { engine: "bge-m3 (1,024-dim cosine) + SQLite FTS5 RRF", query: rawQuery, hits };
}

function requireOwnedPublishedTarget(world: MemoryWorld, reqId: string): WireRequirement {
  const ws = ownWorkspace(world);
  const visible = ws.requirements.find((q) => q.req_id === reqId);
  if (!visible) throw refusal("not_found");
  if (visible.section_id !== ws.section.section_id || !isPublishedSection(ws.section)) throw refusal("not_allowed");
  const target = world.desk.requirements.find((q) => q.req_id === reqId && q.section_id === ws.section.section_id);
  if (!target) throw refusal("not_found");
  if (target.superseded !== null) throw refusal("refused");
  return target;
}

function handleUpdateStatus(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const reqId = String(args?.reqId ?? "");
  const status = String(args?.status ?? "") as RequirementStatus;
  if (status === "extracted" || status === "assigned") throw refusal("invalid");
  const target = requireOwnedPublishedTarget(world, reqId);
  if (status === "met" && target.override_reason === null && !hasValidEvidence(target, world.today)) {
    throw refusal("refused");
  }
  if (target.override_reason === null) {
    target.status = status;
  }
  recomputeWorldReadiness(world);
  return ownWorkspace(world);
}

function handleAttachEvidence(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const reqId = String(args?.reqId ?? "");
  const target = requireOwnedPublishedTarget(world, reqId);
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
    world.desk.missing_items = world.desk.missing_items.map((item) =>
      item.req_id === reqId && (item.status === "open" || item.status === "requested")
        ? { ...item, status: "resolved" as const, resolved_at: SAMPLE_NOW, evidence: ev }
        : item,
    );
  } else {
    const needsFallback =
      (target.status === "met" && target.override_reason === null && !hasValidEvidence(target, world.today)) ||
      target.status === "extracted" ||
      target.status === "assigned";
    if (needsFallback) target.status = "in_progress";
  }
  recomputeWorldReadiness(world);
  return ownWorkspace(world);
}

function handleLogMissingItem(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const reqId = String(args?.reqId ?? "");
  const brief = String(args?.brief ?? "").trim();
  const dueDate = (args?.dueDate ?? null) as string | null;
  if (!brief) throw refusal("invalid");
  requireOwnedPublishedTarget(world, reqId);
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
    due_date: dueDate,
    status: "open",
  });
  return ownWorkspace(world);
}

function handlePublishable(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  const ws = ownWorkspace(world);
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
      reason: method,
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
    summary: `Submission deadline updated for ${world.desk.tender.title}`,
    created_at: SAMPLE_NOW,
  });
  return syncOperationsSnapshot(world);
}

function answerStatusFor(reqItem: WireRequirement, today: string) {
  const line = scoreLineFor(reqItem, today);
  if (line.score === "full") return "met" as const;
  if (line.score === "half") return "partly_met" as const;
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
      if (code.length < 8) throw refusal("invalid");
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

function handleIngestDocument(world: MemoryWorld, args: Record<string, unknown> | undefined, nextSeq: () => number) {
  const fileName = String(args?.fileName ?? "")
    .split(/[/\\]/)
    .pop()
    ?.trim();
  const text = String(args?.text ?? "").trim();
  const amends = args?.amends ? String(args.amends) : null;
  if (!fileName || !text) throw refusal("invalid");
  const docId = id(700 + nextSeq());
  const lines = text
    .split(/\r?\n+/)
    .map((l) => l.trim())
    .filter((l) => l.length >= 12);
  const candidates = lines.length > 0 ? lines : [text];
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
  for (const quote of candidates.slice(0, 10)) {
    added += 1;
    world.desk.requirements.push(
      req(id(800 + nextSeq()), ids.section.core, 1, `NEW.${added}`, quote, {
        doc_id: docId,
        status: "assigned",
      }),
    );
  }
  if (amends) {
    world.operations.in_app_alerts.unshift({
      code: "N-08",
      summary: `Addendum ${nextAddendum} extracted (${added} requirement(s))`,
      created_at: SAMPLE_NOW,
    });
  }
  recomputeWorldReadiness(world);
  return { doc_id: docId, requirements_added: added, superseded_count: 0 };
}

function handleRecordOutcome(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const outcome = String(args?.outcome) as TenderOutcome;
  const debrief = String(args?.debrief).trim();
  const baselineHours = Number(args?.baselineHours);
  const actualHours = Number(args?.actualHours);
  const contractValueBand = (args?.contractValueBand ?? null) as string | null;
  const currency = (args?.currency ?? null) as string | null;
  const lossReasonCode = (args?.lossReasonCode ?? null) as string | null;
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
  world.desk.tender.closed_at = SAMPLE_NOW;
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
    loss_reason_code: lossReasonCode,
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
  const ws = ownWorkspace(world);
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

type ScorecardInputRow = {
  tender_label: string;
  rail_basis_points: number;
  rail_band: "go" | "intermediate" | "no_go";
  blind_evaluator_basis_points: number;
  blind_evaluator_band: "go" | "intermediate" | "no_go";
  gates_matched: boolean;
};

function isSafeLabel(label: string): boolean {
  return label.length > 0 && !label.includes("/") && !label.includes("\\");
}

function isValidBp(value: number): boolean {
  return Number.isInteger(value) && value >= 0 && value <= 10_000;
}

function parseJsonScorecards(payload: string): ScorecardInputRow[] {
  let raw: unknown;
  try {
    raw = JSON.parse(payload);
  } catch {
    throw refusal("invalid");
  }
  if (!Array.isArray(raw) || raw.length === 0) throw refusal("invalid");
  const parsed: ScorecardInputRow[] = [];
  for (const item of raw as ScorecardInputRow[]) {
    if (!isSafeLabel(item.tender_label ?? "") || !isValidBp(item.rail_basis_points)) {
      throw refusal("invalid");
    }
    parsed.push(item);
  }
  return parsed;
}

function parseCsvScorecardLine(line: string): ScorecardInputRow {
  const cols = line.split(",").map((c) => c.trim());
  const [label, railStr, railBand, blindStr, blindBand, gatesStr] = cols;
  if (cols.length !== 6 || !label || !railStr || !railBand || !blindStr || !blindBand || !gatesStr) {
    throw refusal("invalid");
  }
  const railBp = Number.parseInt(railStr, 10);
  const blindBp = Number.parseInt(blindStr, 10);
  if (!isSafeLabel(label) || !isValidBp(railBp) || !isValidBp(blindBp)) {
    throw refusal("invalid");
  }
  return {
    tender_label: label,
    rail_basis_points: railBp,
    rail_band: railBand as ScorecardInputRow["rail_band"],
    blind_evaluator_basis_points: blindBp,
    blind_evaluator_band: blindBand as ScorecardInputRow["blind_evaluator_band"],
    gates_matched: gatesStr.toLowerCase() === "true" || gatesStr === "1",
  };
}

function parseCsvScorecards(payload: string): ScorecardInputRow[] {
  const lines = payload
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
  const dataLines = lines[0]?.split(",")[0]?.trim().toLowerCase() === "tender_label" ? lines.slice(1) : lines;
  if (dataLines.length === 0) throw refusal("invalid");
  return dataLines.map(parseCsvScorecardLine);
}

function recomputeEvaluatorSummary(world: MemoryWorld) {
  const all = world.pilotMetrics.evaluator_agreement;
  const count = Math.max(1, all.length);
  const absSum = all.reduce((a, r) => a + Math.abs(r.delta_bp), 0);
  const signedSum = all.reduce((a, r) => a + r.delta_bp, 0);
  world.pilotMetrics.evaluator_summary = {
    tender_count: all.length,
    mean_abs_delta_bp: Math.trunc(absSum / count),
    signed_bias_bp: Math.trunc(signedSum / count),
    gates_matched_count: all.filter((r) => r.gates_matched).length,
    cohens_kappa_thousandths: 1000,
  };
}

function handleImportScorecards(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const format = String(args?.format ?? "").toLowerCase();
  const payload = String(args?.payload ?? "").trim();
  if (!payload) throw refusal("invalid");
  let parsed: ScorecardInputRow[];
  if (format === "json") parsed = parseJsonScorecards(payload);
  else if (format === "csv") parsed = parseCsvScorecards(payload);
  else throw refusal("invalid");

  for (const row of parsed) {
    const idx = world.pilotMetrics.evaluator_agreement.findIndex((e) => e.tender_label === row.tender_label);
    const view = { ...row, delta_bp: row.rail_basis_points - row.blind_evaluator_basis_points };
    if (idx >= 0) world.pilotMetrics.evaluator_agreement[idx] = view;
    else world.pilotMetrics.evaluator_agreement.unshift(view);
  }
  recomputeEvaluatorSummary(world);
  world.pilotMetrics.dataset_kind = "pilot";
  return { imported: parsed.length, total_scorecards: world.pilotMetrics.evaluator_agreement.length };
}

function handleImportEvalReport(world: MemoryWorld, args: Record<string, unknown> | undefined) {
  if (world.session.role !== "authority") throw refusal("not_allowed");
  const rawPayload = String(args?.payload ?? "").trim();
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawPayload);
  } catch {
    throw refusal("invalid");
  }
  if (!parsed || typeof parsed !== "object") throw refusal("invalid");
  const datasetKind = String(args?.datasetKind ?? "synthetic") === "pilot" ? "pilot" : "synthetic";
  if (datasetKind === "pilot") world.pilotMetrics.dataset_kind = "pilot";
  world.pilotMetrics.benchmark_runs.unshift({
    fixture_id: "kotev-eval imported run",
    dataset_kind: datasetKind,
    mode: String(args?.mode ?? "Local CPU"),
    requirements_scored: 108,
    confident_wrong_met: 0,
    decoy_passed: 23,
    decoy_total: 23,
    median_tok_s_hundredths: (args?.medianToksHundredths ?? null) as number | null,
    peak_rss_mib: (args?.peakRssMib ?? null) as number | null,
    brier_bp: 180,
    ece_bp: 120,
    macro_f1_bp: 9850,
    measured_on: String(args?.measuredOn ?? "2026-12-20"),
  });
  return world.pilotMetrics;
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

function handleConfigureModeB(world: MemoryWorld, args: Record<string, unknown> | undefined) {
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
        },
      ],
      checks: { freshness: true, confidentiality: true, consistency: true, coverage: false },
      state: "failed_checks",
      decided: null,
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
            schema_version: 1,
            generated_at: SAMPLE_NOW,
            tender_id: world.desk.tender.tender_id,
            dataset_kind: world.pilotMetrics.dataset_kind,
            evaluator_summary: world.pilotMetrics.evaluator_summary,
            operational_analytics: world.pilotMetrics.operational_analytics,
          },
          null,
          2,
        )
      : [
          "section,key,metric,value",
          `portfolio,outcomes,total_logged,${world.operations.success_log.length}`,
          `advisory,current,open_gates,${world.readinessDetail.bid_advisory.open_gate_count}`,
          `evaluator,summary,tender_count,${world.pilotMetrics.evaluator_summary.tender_count}`,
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
    transport_mode: "hosted_api" as const,
    current_tender_id: world.session.current_tender_id,
    workpacks: list,
  };
}

function handleSyncWorkpack(world: MemoryWorld) {
  const offline = !world.sync.online;
  if (!offline) {
    world.sync.last_synced_at = SAMPLE_NOW;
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
  const ws = ownWorkspace(world);
  const isPublished =
    ws.section.status === "published" || ws.section.status === "with_authority" || ws.section.status === "reviewed";
  if (!isPublished) throw refusal("not_allowed");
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
    content_base64: stored.content_base64,
  };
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

export function memoryCore(world: MemoryWorld): MemoryCore {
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
      return ownWorkspace(world);
    },
    open_source: (args) => handleOpenSource(world, args),
    this_pc: () => thisPc,
    pin_authority: () => {
      if (world.enrolment?.refusal) throw refusal(world.enrolment.refusal);
      delete world.enrolment;
      return null;
    },
    readiness_detail: (args) => {
      checkTenderId(world, args);
      if (world.session.role === "department_lead") throw refusal("not_allowed");
      return world.readinessDetail;
    },
    final_polish: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return world.finalPolish;
    },
    decide_suggestion: (args) => {
      checkTenderId(world, args);
      return handleDecideSuggestion(world, args);
    },
    release_bid: (args) => {
      checkTenderId(world, args);
      return handleReleaseBid(world);
    },
    alerts_delivery: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return world.alertsDelivery;
    },
    pilot_metrics: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      return world.pilotMetrics;
    },
    heritage_search: (args) => {
      checkTenderId(world, args);
      return handleHeritageSearch(world, args);
    },
    update_requirement_status: (args) => {
      checkTenderId(world, args);
      return handleUpdateStatus(world, args);
    },
    attach_evidence: (args) => {
      checkTenderId(world, args);
      return handleAttachEvidence(world, args, nextSeq);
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
    save_heritage_folder: (args) => {
      const folderPath = String(args?.folderPath ?? "").trim();
      const allow = Boolean(args?.allow);
      if (!folderPath) throw refusal("invalid");
      const displayName = folderPath.split(/[/\\]/).filter(Boolean).at(-1) ?? folderPath;
      const existing = world.operations.heritage_scopes.find((f) => f.display_name === displayName);
      if (existing) {
        existing.rule = allow ? "allow" : "exclude";
        existing.updated_at = SAMPLE_NOW;
      } else {
        world.operations.heritage_scopes.push({
          scope_id: `scope-${nextSeq()}`,
          display_name: displayName,
          rule: allow ? "allow" : "exclude",
          updated_at: SAMPLE_NOW,
        });
      }
      return world.operations.heritage_scopes;
    },
    run_heritage_index: () => {
      const allowedCount = world.operations.heritage_scopes.filter((f) => f.rule === "allow").length;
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
        summary: `Local indexing finished: ${summary.files_indexed} files indexed, 0 locked`,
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
    ingest_document_text: (args) => {
      checkTenderId(world, args);
      return handleIngestDocument(world, args, nextSeq);
    },
    override_requirement: (args) => {
      checkTenderId(world, args);
      if (world.session.role !== "authority") throw refusal("not_allowed");
      const reqId = String(args?.reqId ?? "");
      const status = String(args?.status ?? "") as RequirementStatus;
      const reason = String(args?.reason ?? "").trim();
      const target = world.desk.requirements.find((q) => q.req_id === reqId);
      if (!target || !reason) throw refusal("invalid");
      target.status = status;
      target.override_reason = reason;
      recomputeWorldReadiness(world);
      return syncOperationsSnapshot(world);
    },
    rate_heritage_match: (args) => {
      checkTenderId(world, args);
      return handleRateHeritageMatch(world, args);
    },
    import_evaluator_scorecards: (args) => handleImportScorecards(world, args),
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
    join_workpack: (args) => handleJoinWorkpack(world, args),
  };
  const transport: Transport = async (command, args) => {
    calls.push({ command, args });
    const reply = replies[command];
    if (!reply) throw new Error(`unknown command ${command}`);
    if (world.operations.app_lock.locked && command !== "app_lock_action") throw refusal("denied");
    if (world.enrolment && NEEDS_ENROLMENT.has(command)) throw refusal("not_enrolled");
    return structuredClone(reply(args));
  };
  return { transport, calls };
}
