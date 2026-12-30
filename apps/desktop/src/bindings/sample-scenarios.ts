// Sample-mode operational scenarios and persona switcher for QA, FDE demos and simulation.
// Never imported in `--mode shell` builds: Vite strips it completely from the desktop bundle.
import type { Transport } from "./api";
import { chooseBrowserFiles } from "./browser-files";
import { ids, type MemoryWorld, memoryCore, recomputeWorldReadiness, SAMPLE_NOW, sampleWorld } from "./memory";
import { traceSample } from "./sample-trace";
import type { Department, Role } from "./schema";

export type ScenarioId = "active_blocked" | "final_24h_critical" | "post_addendum" | "ready_go";

export type PersonaId =
  | "authority"
  | "bid_manager"
  | "qa_qc"
  | "hse"
  | "finance"
  | "core_technical"
  | "legal_hr_national_content"
  | "unenrolled";

interface PersonaOption {
  id: PersonaId;
  keyId: string | null;
  person: string;
  role: Role | null;
  department: Department | null;
  timeZone: string;
}

export const PERSONAS: readonly PersonaOption[] = [
  {
    id: "authority",
    keyId: ids.key.authority,
    person: "Ngozi Eze",
    role: "authority",
    department: null,
    timeZone: "Europe/London",
  },
  {
    id: "bid_manager",
    keyId: ids.key.bidManager,
    person: "Ibrahim Sule",
    role: "bid_manager",
    department: null,
    timeZone: "Africa/Lagos",
  },
  {
    id: "qa_qc",
    keyId: ids.key.qaqc,
    person: "Adaeze Nwosu",
    role: "department_lead",
    department: "qa_qc",
    timeZone: "Africa/Lagos",
  },
  {
    id: "hse",
    keyId: ids.key.hse,
    person: "Tunde Bakare",
    role: "department_lead",
    department: "hse",
    timeZone: "Africa/Lagos",
  },
  {
    id: "finance",
    keyId: ids.key.finance,
    person: "Funmi Adeyemi",
    role: "department_lead",
    department: "finance",
    timeZone: "Africa/Lagos",
  },
  {
    id: "core_technical",
    keyId: ids.key.core,
    person: "Emeka Obi",
    role: "department_lead",
    department: "core_technical",
    timeZone: "Africa/Lagos",
  },
  {
    id: "legal_hr_national_content",
    keyId: ids.key.legal,
    person: "Zainab Musa",
    role: "department_lead",
    department: "legal_hr_national_content",
    timeZone: "Africa/Lagos",
  },
  {
    id: "unenrolled",
    keyId: null,
    person: "New Workstation",
    role: null,
    department: null,
    timeZone: "Africa/Lagos",
  },
];

export const SCENARIOS: readonly ScenarioId[] = ["active_blocked", "final_24h_critical", "post_addendum", "ready_go"];

const id = (n: number) => `01900000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const hash = (byte: string) => byte.repeat(32);
const ms = (iso: string) => Date.parse(iso);

function addFinanceRequirements(world: MemoryWorld, docId: string, bidBondMet: boolean) {
  const createdAt = ms("2027-02-27T09:00:00Z");
  const bidBondId = id(52);
  const auditedId = id(53);
  world.desk.requirements.push(
    {
      req_id: bidBondId,
      doc_id: docId,
      section_id: ids.section.finance,
      shared_with: [],
      clause_ref: "9.1.1",
      page: 2,
      quote: "Provide a bank-issued bid security equal to 2% of the tender price under ICC URDG 758.",
      kind: "returnable_document",
      mandatory: true,
      pass_fail: true,
      read_before: [],
      listed_as: null,
      gate_ruling: null,
      counting_ruling: null,
      condition: null,
      weight: 2000,
      confidence: "high",
      status: bidBondMet ? "met" : "not_found",
      override_reason: null,
      evidence: bidBondMet
        ? [
            {
              evidence_id: id(161),
              form: "whole_file",
              content_hash: hash("41"),
              doc_date: "2027-02-18",
              expires_on: "2027-09-15",
            },
          ]
        : [],
      superseded: null,
      extracted_at: createdAt,
    },
    {
      req_id: auditedId,
      doc_id: docId,
      section_id: ids.section.finance,
      shared_with: [],
      clause_ref: "9.2.1",
      page: 3,
      quote: "Provide audited IFRS financial statements for the last three financial years.",
      kind: "returnable_document",
      mandatory: true,
      pass_fail: false,
      read_before: [],
      listed_as: null,
      gate_ruling: null,
      counting_ruling: null,
      condition: null,
      weight: 1000,
      confidence: "high",
      status: "met",
      override_reason: null,
      evidence: [
        {
          evidence_id: id(162),
          form: "whole_file",
          content_hash: hash("42"),
          doc_date: "2026-04-20",
          expires_on: "2027-12-31",
        },
      ],
      superseded: null,
      extracted_at: createdAt,
    },
  );
  const financeSec = world.desk.sections.find((sec) => sec.section_id === ids.section.finance);
  if (financeSec) financeSec.status = bidBondMet ? "published" : "drafting";
  if (!bidBondMet) {
    world.desk.missing_items.push({
      item_id: id(240),
      req_id: bidBondId,
      brief: "Bank-issued 2% bid security (Addendum 1, Clause 9.1.1)",
      required_format: "Original bank guarantee PDF",
      standard_ref: "ICC URDG 758",
      source_hint: "Zenith Trade Finance desk",
      owner_key_id: ids.key.finance,
      status: "requested",
    });
  }
}

function markPastRemindersDelivered(world: MemoryWorld, now: number) {
  world.alertsDelivery.schedule = world.alertsDelivery.schedule.map((slot) =>
    slot.scheduled_at < now && (slot.status === "scheduled" || slot.status === "deferred_quiet")
      ? {
          ...slot,
          status: "delivered" as const,
          attempt_count: Math.max(1, slot.attempt_count),
          quiet_deferred_to: null,
        }
      : slot,
  );
}

function buildFinal24hScenario(): { world: MemoryWorld; now: number } {
  const world = sampleWorld();
  const now = ms("2027-03-09T20:18:00Z");
  world.today = "2027-03-09";
  world.sync = {
    last_synced_at: ms("2027-03-08T10:15:00Z"),
    online: false,
    last_pass: {
      at: ms("2027-03-09T20:10:00Z"),
      n_17: true,
      n_19: true,
      succession_unchecked: 1,
      failure: { code: "unavailable", message: "Work Pack store unreachable while offline" },
      n_17_objects: [],
      from_a_newer_app: 0,
    },
    unsent: 2,
  };
  const iso45001 = world.desk.requirements.find((q) => q.req_id === ids.req.iso45001);
  if (iso45001) {
    iso45001.evidence = [
      {
        evidence_id: id(170),
        form: "whole_file",
        content_hash: hash("31"),
        doc_date: "2027-02-15",
        expires_on: "2030-02-14",
      },
    ];
    iso45001.status = "met";
  }
  world.desk.missing_items = world.desk.missing_items.filter((m) => m.req_id !== ids.req.iso45001);
  world.alertsDelivery.sync_integrity = {
    n_17: true,
    n_19: true,
    clock_offset_minutes: 14,
    succession_unchecked: 1,
    workpack_store_mode: "shared_folder",
    last_pass_failure: "unavailable",
    n_17_objects: [],
    from_a_newer_app: 0,
  };
  markPastRemindersDelivered(world, now);
  world.finalPolish.suggestions = world.finalPolish.suggestions.map((sg) =>
    sg.suggestion_id === ids.suggestion.iso45001Stale
      ? {
          ...sg,
          text: "Our company holds renewed ISO 45001:2018 certificate SGS-NG-2027-0188 valid through 14 February 2030 covering onshore gas pipeline EPC works.",
          sources: [
            {
              source_ref: "OWN-2027-ISO45001",
              title: "Renewed ISO 45001:2018 Certificate (SGS-NG-2027-0188)",
              doc_id: null,
              page: 1,
              doc_date: "2027-02-15",
              stale: false,
              ownership: "ours",
              passage: "ISO 45001:2018 certificate SGS-NG-2027-0188, issued on 15 February 2027.",
              offered_by: null,
            },
          ],
          checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
          state: "passed_checks" as const,
          refusal_reason: null,
        }
      : sg,
  );
  world.alertsDelivery.schedule.unshift(
    {
      alert_id: id(811),
      code: "N-19",
      label: "Clock drift exceeds 10-minute threshold (+14 min)",
      scheduled_at: ms("2027-03-09T20:10:00Z"),
      channel: "in_app",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "delivered",
      quiet_deferred_to: null,
      attempt_count: 1,
      standby_escalated: false,
      error_code: "CLOCK_SKEW_N19",
    },
    {
      alert_id: id(812),
      code: "N-17",
      label: "Work Pack pull contested — 1 succession event unchecked",
      scheduled_at: ms("2027-03-09T20:10:00Z"),
      channel: "sms",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "failed",
      quiet_deferred_to: null,
      attempt_count: 2,
      standby_escalated: true,
      error_code: "WORKPACK_OFFLINE",
    },
  );
  world.alertsDelivery.deliveries.unshift({
    attempt_id: id(861),
    attempted_at: ms("2027-03-09T20:10:05Z"),
    code: "N-17",
    channel: "sms",
    recipient_person: "Ngozi Eze",
    outcome: "escalated_desk",
    error_code: "WORKPACK_OFFLINE",
    standby_used: true,
  });
  world.desk.readiness.computed_at = ms("2027-03-09T20:10:00Z");
  recomputeWorldReadiness(world);
  pushTrend(world, ms("2027-03-09T20:10:00Z"), 1, "ISO 45001 renewed; NCDMB gate still open");
  return { world, now };
}

/** Adds the score of now, or one of an earlier day, as work of the team since the last point. */
function pushTrend(world: MemoryWorld, at: number, gateOpen: number, label: string, score?: number): void {
  const { trend } = world.readinessDetail;
  const { others_basis_points, counts } = world.desk.readiness;
  const basis_points = score ?? others_basis_points ?? 0;
  const work_bp = basis_points - (trend.at(-1)?.basis_points ?? 0);
  trend.push({
    at,
    basis_points,
    gate_open: gateOpen,
    label,
    change: { scope_bp: 0, expired_bp: 0, work_bp },
    counts,
    model: 2,
  });
}

function buildPostAddendumScenario(): { world: MemoryWorld; now: number } {
  const world = sampleWorld();
  const now = ms("2027-03-01T10:00:00Z");
  world.today = "2027-03-01";
  const addendumDoc = {
    doc_id: ids.doc.addendum,
    file_name: "Addendum 1 - Commercial Security and Revised Timeline.pdf",
    sha256: hash("cf"),
    pages: 8,
    kind: "addendum" as const,
    addendum_no: 1,
    readability: { pages_scanned: 8, pages_unreadable: 0, password_protected: false, ocr_confidence: 98 },
    received_at: ms("2027-02-27T09:00:00Z"),
  };
  world.readinessDetail.documents.push(addendumDoc);
  for (const ws of Object.values(world.sections)) {
    ws.documents = [...ws.documents, addendumDoc];
  }
  const replacementIsoId = id(54);
  const oldIso = world.desk.requirements.find((q) => q.req_id === ids.req.iso45001);
  if (oldIso) oldIso.superseded = { replaced_by: replacementIsoId };
  world.desk.requirements.push(
    {
      req_id: replacementIsoId,
      doc_id: ids.doc.addendum,
      section_id: ids.section.hse,
      shared_with: [],
      clause_ref: "A1-6.2.1",
      page: 4,
      quote: "The bidder shall hold a valid ISO 45001 certificate or accredited renewal receipt dated 2027.",
      kind: "returnable_document",
      mandatory: true,
      pass_fail: true,
      read_before: [],
      listed_as: null,
      gate_ruling: null,
      counting_ruling: null,
      condition: null,
      weight: 2000,
      confidence: "high",
      status: "met",
      override_reason: null,
      evidence: [
        {
          evidence_id: id(171),
          form: "whole_file",
          content_hash: hash("31"),
          doc_date: "2027-02-15",
          expires_on: "2030-02-14",
        },
      ],
      superseded: null,
      extracted_at: ms("2027-02-27T09:15:00Z"),
    },
    {
      req_id: id(55),
      doc_id: ids.doc.itt,
      section_id: ids.section.qaqc,
      shared_with: [],
      clause_ref: "5.2.9",
      page: 17,
      quote: "Submit radiographic film storage vault certificate (withdrawn by Addendum 1).",
      kind: "requirement",
      mandatory: false,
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
      superseded: "withdrawn",
      extracted_at: ms("2027-02-02T08:00:00Z"),
    },
  );
  addFinanceRequirements(world, ids.doc.addendum, false);
  const ncdmb = world.desk.requirements.find((q) => q.req_id === ids.req.ncdmbPlan);
  if (ncdmb) {
    ncdmb.status = "met";
    ncdmb.evidence = [
      {
        evidence_id: id(172),
        form: "whole_file",
        content_hash: hash("61"),
        doc_date: "2027-02-21",
        expires_on: "2028-02-21",
      },
    ];
  }
  world.desk.missing_items = world.desk.missing_items.filter(
    (m) => m.req_id !== ids.req.iso45001 && m.req_id !== ids.req.ncdmbPlan,
  );
  if (world.desk.tender.confirmed) {
    world.readinessDetail.deadline_changes.push({
      from_at: world.desk.tender.confirmed.deadline.at,
      from_tz: world.desk.tender.confirmed.deadline.tz,
      to_at: ms("2027-03-14T15:00:00Z"),
      to_tz: "Africa/Lagos",
      reason: "Addendum 1 extended bid closing by four calendar days for commercial bid security issuance.",
      changed_at: ms("2027-02-27T11:30:00Z"),
    });
    world.desk.tender.confirmed.deadline.at = ms("2027-03-14T15:00:00Z");
    world.alertsDelivery.deadline = { at: ms("2027-03-14T15:00:00Z"), tz: "Africa/Lagos" };
  }
  world.readinessDetail.milestones = world.readinessDetail.milestones.map((m) =>
    m.milestone_id === id(703) ? { ...m, due_at: ms("2027-03-11T15:00:00Z") } : m,
  );
  world.alertsDelivery.schedule = [
    ...world.alertsDelivery.schedule.map((slot) =>
      slot.status === "scheduled" || slot.status === "deferred_quiet"
        ? { ...slot, status: "cancelled" as const, quiet_deferred_to: null }
        : slot,
    ),
    {
      alert_id: id(821),
      code: "N-01",
      label: "D-7 revised submission deadline reminder (Addendum 1)",
      scheduled_at: ms("2027-03-07T15:00:00Z"),
      channel: "email",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "scheduled",
      quiet_deferred_to: null,
      attempt_count: 0,
      standby_escalated: false,
      error_code: null,
    },
    {
      alert_id: id(822),
      code: "N-01",
      label: "D-3 revised deadline reminder (Calendar .ics & SMS)",
      scheduled_at: ms("2027-03-11T15:00:00Z"),
      channel: "ics",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "scheduled",
      quiet_deferred_to: null,
      attempt_count: 0,
      standby_escalated: false,
      error_code: null,
    },
    {
      alert_id: id(823),
      code: "N-01",
      label: "D-1 revised final 24-hour reminder",
      scheduled_at: ms("2027-03-13T15:00:00Z"),
      channel: "sms",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "scheduled",
      quiet_deferred_to: null,
      attempt_count: 0,
      standby_escalated: false,
      error_code: null,
    },
    {
      alert_id: id(824),
      code: "N-01",
      label: "Revised submission morning 07:00 alert",
      scheduled_at: ms("2027-03-14T07:00:00Z"),
      channel: "os",
      recipient_person: "Ngozi Eze",
      recipient_role: "authority",
      recipient_tz: "Europe/London",
      status: "scheduled",
      quiet_deferred_to: null,
      attempt_count: 0,
      standby_escalated: false,
      error_code: null,
    },
  ];
  world.finalPolish.suggestions = world.finalPolish.suggestions.map((sg) => {
    if (sg.suggestion_id === ids.suggestion.iso45001Stale) {
      return {
        ...sg,
        req_id: replacementIsoId,
        clause_ref: "A1-6.2.1",
        doc_id: ids.doc.addendum,
        page: 4,
        text: "Our company holds renewed ISO 45001:2018 certificate SGS-NG-2027-0188 valid through 14 February 2030 (Addendum 1 clause A1-6.2.1).",
        sources: [
          {
            source_ref: "OWN-2027-ISO45001",
            title: "Renewed ISO 45001:2018 Certificate (SGS-NG-2027-0188)",
            doc_id: null,
            page: 1,
            doc_date: "2027-02-15",
            stale: false,
            ownership: "ours",
            passage: "ISO 45001:2018 certificate SGS-NG-2027-0188, issued on 15 February 2027.",
            offered_by: null,
          },
        ],
        checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
        state: "passed_checks" as const,
        refusal_reason: null,
      };
    }
    return sg;
  });
  world.sync.last_synced_at = ms("2027-03-01T09:45:00Z");
  recomputeWorldReadiness(world);
  pushTrend(world, ms("2027-03-01T09:50:00Z"), 1, "Addendum 1 absorbed; Finance gate open");
  world.desk.readiness.computed_at = ms("2027-03-01T09:50:00Z");
  return { world, now };
}

function buildReadyGoScenario(): { world: MemoryWorld; now: number } {
  const world = sampleWorld();
  const now = ms("2027-03-08T11:30:00Z");
  world.today = "2027-03-08";
  addFinanceRequirements(world, ids.doc.itt, true);
  for (const requirement of world.desk.requirements) {
    requirement.status = "met";
    const hasValid =
      requirement.override_reason !== null ||
      requirement.evidence.some((e) => e.expires_on === null || e.expires_on >= world.today);
    if (!hasValid) {
      requirement.evidence = [
        {
          evidence_id: id(180 + Number.parseInt(requirement.req_id.slice(-2), 16)),
          form: "whole_file",
          content_hash: hash("99"),
          doc_date: "2027-02-20",
          expires_on: "2029-12-31",
        },
      ];
    }
  }
  for (const sec of world.desk.sections) {
    sec.status = "published";
  }
  world.desk.missing_items = world.desk.missing_items.map((item, idx) => {
    if (item.status !== "open" && item.status !== "requested") return item;
    const reqEv = world.desk.requirements.find((q) => q.req_id === item.req_id)?.evidence.at(-1);
    return {
      ...item,
      status: "resolved" as const,
      resolved_at: ms("2027-03-07T16:00:00Z"),
      evidence: reqEv ?? {
        evidence_id: id(190 + idx),
        form: "whole_file" as const,
        content_hash: hash("99"),
        doc_date: "2027-02-20",
        expires_on: "2029-12-31",
      },
    };
  });
  markPastRemindersDelivered(world, now);
  world.finalPolish.suggestions = world.finalPolish.suggestions.map((sg) => {
    if (sg.suggestion_id === ids.suggestion.routeSurvey) {
      return {
        ...sg,
        state: "accepted" as const,
        decided: {
          accepted: true,
          by_person: "Ngozi Eze",
          at: ms("2027-03-08T10:15:00Z"),
          reason: "The draft leaves the interval of the boreholes open",
        },
      };
    }
    if (sg.state === "failed_checks") {
      return {
        ...sg,
        state: "rejected" as const,
        decided: { accepted: false, by_person: "Ngozi Eze", at: ms("2027-03-08T10:20:00Z"), reason: null },
      };
    }
    return sg;
  });
  traceSample(world);
  world.desk.readiness.computed_at = ms("2027-03-08T11:20:00Z");
  world.sync.last_synced_at = ms("2027-03-08T11:25:00Z");
  recomputeWorldReadiness(world);
  pushTrend(world, ms("2027-03-04T16:00:00Z"), 1, "HSE & Legal evidence attached", 8940);
  pushTrend(world, ms("2027-03-08T11:20:00Z"), 0, "All 5 sections published — GO");
  return { world, now };
}

export function buildScenarioWorld(scenario: ScenarioId, persona: PersonaId): { world: MemoryWorld; now: number } {
  const built =
    scenario === "final_24h_critical"
      ? buildFinal24hScenario()
      : scenario === "post_addendum"
        ? buildPostAddendumScenario()
        : scenario === "ready_go"
          ? buildReadyGoScenario()
          : { world: sampleWorld(), now: SAMPLE_NOW };
  const chosen = PERSONAS.find((p) => p.id === persona) ?? PERSONAS[0];
  if (!chosen) return built;
  if (chosen.id === "unenrolled" || chosen.keyId === null || chosen.role === null) {
    built.world.enrolment = { refusal: null };
  } else {
    delete built.world.enrolment;
    built.world.session = {
      key_id: chosen.keyId,
      person: chosen.person,
      role: chosen.role,
      department: chosen.department,
      time_zone: chosen.timeZone,
      current_tender_id: ids.tender,
    };
  }
  return built;
}

export interface SampleController {
  readonly scenario: ScenarioId;
  readonly persona: PersonaId;
  readonly scenarios: readonly ScenarioId[];
  readonly personas: readonly PersonaOption[];
  readonly transport: Transport;
  readonly clock: () => number;
  setScenario(next: ScenarioId): void;
  setPersona(next: PersonaId): void;
  reset(): void;
  subscribe(listener: () => void): () => void;
}

export function createSampleController(
  initialScenario: ScenarioId = "active_blocked",
  initialPersona: PersonaId = "authority",
): SampleController {
  let scenario = initialScenario;
  let persona = initialPersona;
  let state = buildScenarioWorld(scenario, persona);
  let anchorRealNow = Date.now();
  let core = memoryCore(state.world, chooseBrowserFiles);
  const listeners = new Set<() => void>();

  const notify = () => {
    for (const fn of listeners) fn();
  };

  const rebuild = (nextScenario: ScenarioId, nextPersona: PersonaId) => {
    scenario = nextScenario;
    persona = nextPersona;
    state = buildScenarioWorld(scenario, persona);
    anchorRealNow = Date.now();
    core = memoryCore(state.world, chooseBrowserFiles);
    notify();
  };

  return {
    get scenario() {
      return scenario;
    },
    get persona() {
      return persona;
    },
    scenarios: SCENARIOS,
    personas: PERSONAS,
    transport: async (command, args) => {
      const reply = await core.transport(command, args);
      if ((command === "pin_authority" || command === "start_organisation") && persona === "unenrolled") {
        persona = PERSONAS.find((p) => p.keyId === state.world.session.key_id)?.id ?? "authority";
        notify();
      }
      return reply;
    },
    clock: () => state.now + (Date.now() - anchorRealNow),
    setScenario(next) {
      rebuild(next, persona);
    },
    setPersona(next) {
      persona = next;
      const chosen = PERSONAS.find((p) => p.id === next);
      if (chosen) {
        if (chosen.id === "unenrolled" || chosen.keyId === null || chosen.role === null) {
          state.world.enrolment = { refusal: null };
        } else {
          delete state.world.enrolment;
          state.world.session = {
            key_id: chosen.keyId,
            person: chosen.person,
            role: chosen.role,
            department: chosen.department,
            time_zone: chosen.timeZone,
            current_tender_id: ids.tender,
          };
        }
      }
      notify();
    },
    reset() {
      rebuild(scenario, persona);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
