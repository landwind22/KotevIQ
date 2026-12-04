// An in-memory core for tests and `pnpm dev`. It answers the same commands as the Rust core
// with wire-shaped JSON, so every reply still goes through the Zod contract in api.ts.
// The tender, people and organisations below are fictional.
import type { z } from "zod";
import type { Transport } from "./api";
import type { AuthorityDesk, ErrorCode, SectionWorkspace, Session, SyncStatus, ThisPc } from "./schema";

type WireSession = z.input<typeof Session>;
type WireSync = z.input<typeof SyncStatus>;
type WireDesk = z.input<typeof AuthorityDesk>;
type WireSection = z.input<typeof SectionWorkspace>;

export interface MemoryWorld {
  session: WireSession;
  sync: WireSync;
  desk: WireDesk;
  /** Keyed by the session's key ID: the core answers `my_section` for the signed-in key only. */
  sections: Record<string, WireSection>;
  enrolment?: { refusal: ErrorCode | null };
}

/** A UUIDv7 with a fixed timestamp part, so fixtures stay readable and deterministic. */
const id = (n: number) => `01900000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const hash = (byte: string) => byte.repeat(32);
const ms = (iso: string) => Date.parse(iso);

export const ids = {
  tender: hash("01"),
  org: id(2),
  doc: { itt: id(10), addendum: id(11) },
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

type Req = WireDesk["requirements"][number];
function req(
  reqId: string,
  sectionId: string,
  page: number,
  clause: string,
  quote: string,
  extra: Partial<Req> = {},
): Req {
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

function requirements(): Req[] {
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

type SectionReadiness = WireDesk["readiness"]["sections"][number];
type Line = SectionReadiness["lines"][number];
function line(reqId: string, weight: number, score: Line["score"], reason: Line["reason"], blocks = false): Line {
  return { req_id: reqId, weight, score, reason, blocks_gate: blocks };
}

function hseReadiness(): SectionReadiness {
  return {
    section_id: s.hse,
    basis_points: 3750,
    band: "no_go",
    gate_open: 1,
    lines: [
      line(r.iso45001, 2000, "zero", "met_but_evidence_expired", true),
      line(r.hsePlan, 1000, "full", "met_with_evidence"),
      line(r.ltiStats, 1000, "half", "partly_met"),
    ],
  };
}

// The numbers the core's Tally produces for these requirements on 26 February 2027.
// QA/QC 7000/8000 = 8750 bp, HSE 3000/8000 = 3750 bp, Finance nothing to score,
// Core Technical 10000/10000, Legal 2000/8000 = 2500 bp; tender 22000/34000 = 6470 bp.
function readiness(): WireDesk["readiness"] {
  return {
    basis_points: 6470,
    band: "intermediate",
    blocked: true,
    computed_at: ms("2027-02-26T08:55:00Z"),
    thresholds: { go_bp: 9900, intermediate_bp: 6000 },
    sections: [
      {
        section_id: s.qaqc,
        basis_points: 8750,
        band: "intermediate",
        gate_open: 0,
        lines: [
          line(r.iso9001, 2000, "full", "met_with_evidence"),
          line(r.weldingItp, 1000, "half", "partly_met"),
          line(r.wpsPqr, 1000, "full", "met_with_evidence"),
        ],
      },
      hseReadiness(),
      { section_id: s.finance, basis_points: null, band: null, gate_open: 0, lines: [] },
      {
        section_id: s.core,
        basis_points: 10000,
        band: "go",
        gate_open: 0,
        lines: [
          line(r.routeSurvey, 3000, "full", "met_with_evidence"),
          line(r.hydrotest, 1000, "full", "met_with_evidence"),
          line(r.references, 1000, "full", "met_with_evidence"),
        ],
      },
      {
        section_id: s.legal,
        basis_points: 2500,
        band: "no_go",
        gate_open: 1,
        lines: [
          line(r.ncdmbPlan, 2000, "zero", "not_found", true),
          line(r.cacCert, 1000, "full", "met_by_authority_reason"),
          line(r.taxClearance, 1000, "zero", "not_answered_yet"),
        ],
      },
    ],
  };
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

// A function, not a constant: tests change their own copy of the world.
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
  const hseSection = section(s.hse, "hse", k.hse, "drafting");
  const desk: WireDesk = {
    tender: theTender,
    readiness: readiness(),
    sections: [
      section(s.qaqc, "qa_qc", k.qaqc, "published"),
      hseSection,
      section(s.finance, "finance", k.finance, "not_started"),
      section(s.core, "core_technical", k.core, "published"),
      section(s.legal, "legal_hr_national_content", k.legal, "drafting"),
    ],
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
  const hseWorkspace: WireSection = {
    tender: theTender,
    section: hseSection,
    readiness: hseReadiness(),
    thresholds: desk.readiness.thresholds,
    requirements: reqs.filter((q) => q.section_id === s.hse),
    documents: [
      {
        doc_id: ids.doc.itt,
        file_name: "ITT Volume 1 - Instructions and Requirements.pdf",
        sha256: hash("cd"),
        pages: 120,
        kind: "main",
        readability: { pages_scanned: 120, pages_unreadable: 0, password_protected: false, ocr_confidence: null },
        received_at: created,
      },
    ],
    material: [
      {
        req_id: r.hsePlan,
        title: "HSE plan, Escravos spur line 2025",
        origin: "own_record",
        page: 3,
        doc_date: "2025-04-11",
        stale: false,
      },
      {
        req_id: r.hsePlan,
        title: "ISO 45001:2018 clause 6.1 planning guidance",
        origin: "external",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2018-03-12",
        page: 12,
        stale: false,
      },
      {
        req_id: r.ltiStats,
        title: "Annual HSE statistics 2021",
        origin: "own_record",
        page: 1,
        doc_date: "2022-01-15",
        stale: true,
      },
    ],
  };
  return {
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
    sections: { [k.hse]: hseWorkspace },
  };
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

const NEEDS_ENROLMENT = new Set(["session", "authority_desk", "my_section", "open_source"]);
const refusal = (code: ErrorCode) => ({ code, message: `The core refused: ${code}` });

export interface MemoryCore {
  transport: Transport;
  /** Every command the interface sent, in order, so tests can assert what reached the core. */
  calls: { command: string; args: Record<string, unknown> | undefined }[];
}

export function memoryCore(world: MemoryWorld): MemoryCore {
  const calls: MemoryCore["calls"] = [];
  const replies: Record<string, () => unknown> = {
    session: () => world.session,
    sync_status: () => world.sync,
    authority_desk: () => world.desk,
    my_section: () => world.sections[world.session.key_id] ?? null,
    open_source: () => null,
    this_pc: () => thisPc,
    pin_authority: () => {
      if (world.enrolment?.refusal) throw refusal(world.enrolment.refusal);
      delete world.enrolment;
      return null;
    },
  };
  const transport: Transport = async (command, args) => {
    calls.push({ command, args });
    const reply = replies[command];
    if (!reply) throw new Error(`unknown command ${command}`);
    if (world.enrolment && NEEDS_ENROLMENT.has(command)) throw refusal("not_enrolled");
    return structuredClone(reply());
  };
  return { transport, calls };
}
