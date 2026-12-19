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
  PilotMetrics,
  ReadinessDetail,
  RequirementStatus,
  SectionWorkspace,
  Session,
  SyncStatus,
  ThisPc,
} from "./schema";

type WireSession = z.input<typeof Session>;
type WireSync = z.input<typeof SyncStatus>;
type WireDesk = z.input<typeof AuthorityDesk>;
type WireSection = z.input<typeof SectionWorkspace>;
type WireReadinessDetail = z.input<typeof ReadinessDetail>;
type WireFinalPolish = z.input<typeof FinalPolish>;
type WireAlertsDelivery = z.input<typeof AlertsDelivery>;
type WirePilotMetrics = z.input<typeof PilotMetrics>;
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
  heritageCorpus: Record<Department, WireHeritageHit[]>;
  /** Tender-zone calendar day used when evaluating evidence expiry during interactive updates. */
  today: string;
  enrolment?: { refusal: ErrorCode | null };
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
): Section {
  return { section_id: sectionId, department, owner_key_id: owner, status, versions: [] };
}

export function sampleWorld(): MemoryWorld {
  const reqs = requirements();
  const theTender = tender();
  const docs = sampleDocuments(ids, created);
  const materialByDept = sampleMaterialByDept(ids);
  const allSections: Section[] = [
    section(s.qaqc, "qa_qc", k.qaqc, "published"),
    section(s.hse, "hse", k.hse, "drafting"),
    section(s.finance, "finance", k.finance, "not_started"),
    section(s.core, "core_technical", k.core, "published"),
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
    heritageCorpus: sampleHeritageCorpus(),
    today: "2027-02-26",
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
  };
  const transport: Transport = async (command, args) => {
    calls.push({ command, args });
    const reply = replies[command];
    if (!reply) throw new Error(`unknown command ${command}`);
    if (world.enrolment && NEEDS_ENROLMENT.has(command)) throw refusal("not_enrolled");
    return structuredClone(reply(args));
  };
  return { transport, calls };
}
