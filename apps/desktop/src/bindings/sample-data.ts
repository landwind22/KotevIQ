// Synthetic world fixtures across all five departments, source pages, Final Polish
// tracked changes, reminder schedules, pilot telemetry, and hybrid heritage search records.
// All organisations, people, tenders and numbers are fictional; CPU benchmark rows mirror the
// verified local runs recorded in governance/ai_risk_manifest.yaml.
import type { z } from "zod";
import type {
  AlertsDelivery,
  Department,
  FinalPolish,
  HeritageSearch,
  PilotMetrics,
  ReadinessDetail,
  SectionWorkspace,
  SourcePage,
} from "./schema";

type WireSourcePage = z.input<typeof SourcePage>;
type WireReadinessDetail = z.input<typeof ReadinessDetail>;
type WireFinalPolish = z.input<typeof FinalPolish>;
type WireAlertsDelivery = z.input<typeof AlertsDelivery>;
type WirePilotMetrics = z.input<typeof PilotMetrics>;
type WireHeritageHit = z.input<typeof HeritageSearch>["hits"][number];
type WireMaterial = z.input<typeof SectionWorkspace>["material"][number];
type WireDocument = z.input<typeof SectionWorkspace>["documents"][number];

const id = (n: number) => `01900000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const hash = (byte: string) => byte.repeat(32);
const ms = (iso: string) => Date.parse(iso);

export interface SampleIds {
  readonly tender: string;
  readonly doc: { readonly itt: string; readonly addendum: string; readonly annex: string };
  readonly key: {
    readonly authority: string;
    readonly bidManager: string;
    readonly qaqc: string;
    readonly hse: string;
    readonly finance: string;
    readonly core: string;
    readonly legal: string;
  };
  readonly section: {
    readonly qaqc: string;
    readonly hse: string;
    readonly finance: string;
    readonly core: string;
    readonly legal: string;
  };
  readonly req: {
    readonly iso9001: string;
    readonly weldingItp: string;
    readonly wpsPqr: string;
    readonly iso45001: string;
    readonly hsePlan: string;
    readonly ltiStats: string;
    readonly routeSurvey: string;
    readonly hydrotest: string;
    readonly references: string;
    readonly ncdmbPlan: string;
    readonly cacCert: string;
    readonly taxClearance: string;
  };
  readonly suggestion: {
    readonly routeSurvey: string;
    readonly weldingExternal: string;
    readonly iso45001Stale: string;
    readonly ncdmbConf: string;
    readonly ltiNoSource: string;
    readonly wpsAccepted: string;
  };
}

export function sampleDocuments(ids: SampleIds, created: number): WireDocument[] {
  return [
    {
      doc_id: ids.doc.itt,
      file_name: "ITT Volume 1 - Instructions and Requirements.pdf",
      sha256: hash("cd"),
      pages: 120,
      kind: "main",
      readability: { pages_scanned: 120, pages_unreadable: 0, password_protected: false, ocr_confidence: null },
      received_at: created,
    },
    {
      doc_id: ids.doc.annex,
      file_name: "Annex A - Technical Specifications and Schedules.pdf",
      sha256: hash("ce"),
      pages: 48,
      kind: "annex",
      readability: { pages_scanned: 48, pages_unreadable: 2, password_protected: false, ocr_confidence: 91 },
      received_at: created + 3_600_000,
    },
  ];
}

export function sampleMaterialByDept(ids: SampleIds): Record<Department, WireMaterial[]> {
  const { req: r } = ids;
  return {
    qa_qc: [
      {
        req_id: r.weldingItp,
        title: "Mainline welding ITP, Brass gas spur 2025",
        origin: "own_record",
        page: 7,
        doc_date: "2025-09-14",
        stale: false,
      },
      {
        req_id: r.weldingItp,
        title: "API 1104 22nd Edition welding inspection checklist",
        origin: "external",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2021-07-01",
        page: 18,
        stale: false,
      },
      {
        req_id: r.iso9001,
        title: "ISO 9001:2015 surveillance certificate 2026",
        origin: "own_record",
        page: 1,
        doc_date: "2026-03-10",
        stale: false,
      },
    ],
    hse: [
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
    finance: [
      {
        req_id: id(53),
        title: "Audited financial statements 2025",
        origin: "own_record",
        page: 4,
        doc_date: "2026-04-20",
        stale: false,
      },
      {
        req_id: id(52),
        title: "ICC URDG 758 demand guarantee model wording",
        origin: "external",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2010-07-01",
        page: 9,
        stale: false,
      },
    ],
    core_technical: [
      {
        req_id: r.routeSurvey,
        title: "Geotechnical route survey method, Obiafu-Obrikom 2025",
        origin: "own_record",
        page: 11,
        doc_date: "2025-11-05",
        stale: false,
      },
      {
        req_id: r.hydrotest,
        title: "ASME B31.8 hydrostatic pressure testing standard",
        origin: "external",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2022-10-15",
        page: 26,
        stale: false,
      },
    ],
    legal_hr_national_content: [
      {
        req_id: r.ncdmbPlan,
        title: "NCDMB Nigerian Content Plan template, Lot 2 2025",
        origin: "own_record",
        page: 5,
        doc_date: "2025-07-19",
        stale: false,
      },
      {
        req_id: r.ncdmbPlan,
        title: "NOGICD Act Schedule A minimum local content thresholds",
        origin: "external",
        source: "Reference Library",
        jurisdiction: "Nigeria",
        effective_date: "2010-04-22",
        page: 14,
        stale: false,
      },
      {
        req_id: r.taxClearance,
        title: "FIRS Tax Clearance Certificate 2022-2024",
        origin: "own_record",
        page: 1,
        doc_date: "2025-01-12",
        stale: true,
      },
    ],
  };
}

export function sampleHeritageCorpus(): Record<Department, WireHeritageHit[]> {
  return {
    qa_qc: [
      {
        hit_id: id(601),
        title: "Mainline welding ITP rev 4, Brass gas spur 2025",
        excerpt:
          "100% AUT/RT weld inspection coverage on 24-inch API 5L X65 mainline girth welds with hold points prior to lowering-in.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2025-09-14",
        expires_on: "2028-09-14",
        stale: false,
        page: 7,
        rrf_score_bp: 9420,
        lexical_rank: 1,
        semantic_rank: 1,
        content_hash: hash("21"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(602),
        title: "API 1104 22nd Edition welding qualification guide",
        excerpt:
          "Procedure qualification records shall list base metal grade, wall thickness range, filler classification and destructive test results.",
        origin: "external",
        ownership: "not_ours",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2021-07-01",
        doc_date: null,
        expires_on: null,
        stale: false,
        page: 18,
        rrf_score_bp: 8150,
        lexical_rank: 3,
        semantic_rank: 2,
        content_hash: hash("22"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(603),
        title: "ISO 9001:2015 Certificate (BVQ-NG-2026-0412)",
        excerpt:
          "Certified quality management system covering onshore pipeline EPC design, procurement, welding and commissioning through March 2029.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2026-03-10",
        expires_on: "2029-03-10",
        stale: false,
        page: 1,
        rrf_score_bp: 7890,
        lexical_rank: 2,
        semantic_rank: 4,
        content_hash: hash("23"),
        rated_useful: null,
        rated_forgotten: null,
      },
    ],
    hse: [
      {
        hit_id: id(611),
        title: "Renewed ISO 45001:2018 Certificate (SGS-NG-2027-0188)",
        excerpt:
          "Occupational Health and Safety Management System recertified for onshore gas pipeline EPC works; valid 15 Feb 2027 to 14 Feb 2030.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2027-02-15",
        expires_on: "2030-02-14",
        stale: false,
        page: 1,
        rrf_score_bp: 9640,
        lexical_rank: 1,
        semantic_rank: 1,
        content_hash: hash("31"),
        rated_useful: true,
        rated_forgotten: true,
      },
      {
        hit_id: id(612),
        title: "Signed LTI and TRIR safety ledger 2022-2026",
        excerpt:
          "4.82 million work-hours across pipeline EPC projects from 2022 through 2026 with zero fatalities and 0.14 TRIR, verified by HSE Director.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2027-01-20",
        expires_on: "2028-01-20",
        stale: false,
        page: 2,
        rrf_score_bp: 8840,
        lexical_rank: 2,
        semantic_rank: 2,
        content_hash: hash("32"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(613),
        title: "ISO 45001:2018 clause 6.1 hazard identification guide",
        excerpt:
          "Organisations shall maintain documented hazard identification covering routine, non-routine, trenching, lifting and pressure-testing activities.",
        origin: "external",
        ownership: "not_ours",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2018-03-12",
        doc_date: null,
        expires_on: null,
        stale: false,
        page: 12,
        rrf_score_bp: 7910,
        lexical_rank: 4,
        semantic_rank: 3,
        content_hash: hash("33"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(614),
        title: "Annual HSE statistics 2021 (superseded)",
        excerpt: "Historical 2021 safety record retained for archive only; outside the five-year tender lookback.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2022-01-15",
        expires_on: "2026-12-31",
        stale: true,
        page: 1,
        rrf_score_bp: 4210,
        lexical_rank: 5,
        semantic_rank: 7,
        content_hash: hash("34"),
        rated_useful: null,
        rated_forgotten: null,
      },
    ],
    finance: [
      {
        hit_id: id(621),
        title: "Bank bid security facility letter, Zenith Trade Finance 2027",
        excerpt:
          "Confirmed irrevocable bid bond facility up to 2.5% of contract value under ICC URDG 758, valid 180 days from bid closing.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2027-02-18",
        expires_on: "2027-09-15",
        stale: false,
        page: 1,
        rrf_score_bp: 9380,
        lexical_rank: 1,
        semantic_rank: 1,
        content_hash: hash("41"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(622),
        title: "Audited IFRS financial statements 2023-2025",
        excerpt:
          "Unqualified audit opinion across three consecutive financial years confirming working capital ratio above 1.8x.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2026-04-20",
        expires_on: "2027-12-31",
        stale: false,
        page: 4,
        rrf_score_bp: 8710,
        lexical_rank: 2,
        semantic_rank: 2,
        content_hash: hash("42"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(623),
        title: "ICC URDG 758 model demand guarantee text",
        excerpt: "Standard demand guarantee language for infrastructure bid bonds issued by tier-1 commercial banks.",
        origin: "external",
        ownership: "not_ours",
        source: "Reference Library",
        jurisdiction: "International",
        effective_date: "2010-07-01",
        doc_date: null,
        expires_on: null,
        stale: false,
        page: 9,
        rrf_score_bp: 7400,
        lexical_rank: 3,
        semantic_rank: 3,
        content_hash: hash("43"),
        rated_useful: null,
        rated_forgotten: null,
      },
    ],
    core_technical: [
      {
        hit_id: id(631),
        title: "Geotechnical route survey and LiDAR method 2025",
        excerpt:
          "Combined RTK-GNSS corridor survey, CPT boreholes at 500 m intervals, and HDD river-crossing soil profiling.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2025-11-05",
        expires_on: "2028-11-05",
        stale: false,
        page: 11,
        rrf_score_bp: 9510,
        lexical_rank: 1,
        semantic_rank: 1,
        content_hash: hash("51"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(632),
        title: "Completed 24-inch to 36-inch pipeline reference dossier",
        excerpt:
          "Four completed high-pressure transmission loops (24-inch, 28-inch, 30-inch, 36-inch) with client completion certificates.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2026-08-12",
        expires_on: null,
        stale: false,
        page: 2,
        rrf_score_bp: 9120,
        lexical_rank: 2,
        semantic_rank: 2,
        content_hash: hash("52"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(633),
        title: "JV partner trenchless HDD summary (third-party)",
        excerpt:
          "Subcontractor capability summary from 2024 consortium bid; do not claim as direct prime track record.",
        origin: "own_record",
        ownership: "not_ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2024-06-10",
        expires_on: null,
        stale: false,
        page: 6,
        rrf_score_bp: 6820,
        lexical_rank: 4,
        semantic_rank: 3,
        content_hash: hash("53"),
        rated_useful: null,
        rated_forgotten: null,
      },
    ],
    legal_hr_national_content: [
      {
        hit_id: id(641),
        title: "NCDMB-approved Nigerian Content Plan (NCDMB-2027-094)",
        excerpt:
          "Regulator-endorsed Nigerian Content Plan committing 78% Nigerian engineering man-hours and in-country line-pipe coating.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2027-02-21",
        expires_on: "2028-02-21",
        stale: false,
        page: 1,
        rrf_score_bp: 9590,
        lexical_rank: 1,
        semantic_rank: 1,
        content_hash: hash("61"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(642),
        title: "FIRS Tax Clearance Certificates 2024-2026",
        excerpt:
          "Verified electronic tax clearance certificates for assessment years 2024, 2025 and 2026 with FIRS verification QR reference.",
        origin: "own_record",
        ownership: "ours",
        source: null,
        jurisdiction: null,
        effective_date: null,
        doc_date: "2027-01-30",
        expires_on: "2027-12-31",
        stale: false,
        page: 1,
        rrf_score_bp: 9240,
        lexical_rank: 2,
        semantic_rank: 2,
        content_hash: hash("62"),
        rated_useful: null,
        rated_forgotten: null,
      },
      {
        hit_id: id(643),
        title: "NOGICD Act Schedule A local content thresholds",
        excerpt:
          "Statutory minimum Nigerian content percentages for onshore pipeline fabrication, welding, coating and inspection.",
        origin: "external",
        ownership: "not_ours",
        source: "Reference Library",
        jurisdiction: "Nigeria",
        effective_date: "2010-04-22",
        doc_date: null,
        expires_on: null,
        stale: false,
        page: 14,
        rrf_score_bp: 7680,
        lexical_rank: 3,
        semantic_rank: 3,
        content_hash: hash("63"),
        rated_useful: null,
        rated_forgotten: null,
      },
    ],
  };
}

export function sampleReadinessDetail(ids: SampleIds, created: number): WireReadinessDetail {
  return {
    documents: sampleDocuments(ids, created),
    milestones: [
      {
        milestone_id: id(701),
        label: "HSE renewed ISO 45001 certificate due",
        due_at: ms("2027-03-03T16:00:00Z"),
        department: "hse",
      },
      {
        milestone_id: id(702),
        label: "Legal NCDMB approval letter sign-off",
        due_at: ms("2027-03-05T16:00:00Z"),
        department: "legal_hr_national_content",
      },
      {
        milestone_id: id(703),
        label: "Authority Final Polish freeze (D-3)",
        due_at: ms("2027-03-07T15:00:00Z"),
        department: null,
      },
    ],
    trend: [
      { at: ms("2027-02-05T10:00:00Z"), basis_points: 1850, gate_open: 3, label: "Extraction complete" },
      { at: ms("2027-02-12T15:30:00Z"), basis_points: 4120, gate_open: 3, label: "Core Technical draft" },
      { at: ms("2027-02-19T14:00:00Z"), basis_points: 5880, gate_open: 2, label: "QA/QC and Core published" },
      { at: ms("2027-02-26T08:55:00Z"), basis_points: 6470, gate_open: 2, label: "Latest Compliance Rail pass" },
    ],
    deadline_changes: [],
    forecast: {
      snapshots_used: 4,
      velocity_bp_per_day: 215,
      projected_bp_at_deadline: 9050,
      estimated_days_to_go: 16,
      risk: "at_risk",
    },
    bid_advisory: {
      recommendation: "conditional_bid",
      open_gate_count: 2,
      current_bp: 6470,
      days_to_deadline: 12,
      expiring_evidence_count: 1,
      historical_sample_size: 1,
      historical_win_rate_bp: null,
      historical_win_ci_low_bp: null,
      historical_win_ci_high_bp: null,
      dimensions: [
        { code: "gate_compliance", status: "critical", value_bp: null, detail_count: 2 },
        { code: "readiness_score", status: "caution", value_bp: 6470, detail_count: 9900 },
        { code: "schedule_margin", status: "caution", value_bp: null, detail_count: 12 },
        { code: "evidence_freshness", status: "critical", value_bp: null, detail_count: 1 },
        { code: "historical_win_rate", status: "insufficient_data", value_bp: null, detail_count: 1 },
      ],
      counterfactuals: [
        { req_id: ids.req.iso45001, blocks_gate: true, score_impact_bp: 1176 },
        { req_id: ids.req.ncdmbPlan, blocks_gate: true, score_impact_bp: 1176 },
        { req_id: ids.req.taxClearance, blocks_gate: false, score_impact_bp: 588 },
      ],
    },
    expiring_evidence: [
      {
        req_id: ids.req.iso45001,
        section_id: ids.section.hse,
        evidence_id: id(103),
        expires_on: "2027-01-31",
        days_remaining: -26,
        blocks_gate: true,
        expires_before_deadline: true,
      },
    ],
  };
}

export function sampleFinalPolish(
  ids: SampleIds,
  tenderTitle: string,
  requirements: { req_id: string; quote: string }[],
): WireFinalPolish {
  const quoteOf = (reqId: string) => requirements.find((q) => q.req_id === reqId)?.quote ?? tenderTitle;
  const { req: r, suggestion: sg } = ids;
  return {
    tender_id: ids.tender,
    tender_title: tenderTitle,
    tender_status: "open",
    round: 1,
    blocked: true,
    open_gates: 2,
    overall_basis_points: 6470,
    overall_band: "intermediate",
    suggestions: [
      {
        suggestion_id: sg.routeSurvey,
        req_id: r.routeSurvey,
        clause_ref: "7.1.2",
        doc_id: ids.doc.itt,
        page: 31,
        department: "core_technical",
        round: 1,
        anchor: "Section 7.1 — Route Survey & Geotechnical Investigation",
        original_excerpt: quoteOf(r.routeSurvey),
        text: "The contractor will execute an RTK-GNSS corridor survey paired with cone penetration test (CPT) boreholes at 500 m intervals and dedicated HDD crossing soil profiling, matching the methodology completed on the Obiafu-Obrikom 2025 loop.",
        origin: "own_record",
        external_meta: null,
        sources: [
          {
            source_ref: "OWN-2025-GEO-11",
            title: "Geotechnical route survey method, Obiafu-Obrikom 2025",
            doc_id: null,
            page: 11,
            doc_date: "2025-11-05",
            stale: false,
            ownership: "ours",
            passage:
              "The corridor was surveyed with RTK-GNSS. Cone penetration tests were run in boreholes at 500 m intervals, and a soil profile was drawn for each HDD crossing.",
          },
        ],
        checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
        state: "passed_checks",
        decided: null,
        refusal_reason: null,
      },
      {
        suggestion_id: sg.weldingExternal,
        req_id: r.weldingItp,
        clause_ref: "5.1.4",
        doc_id: ids.doc.itt,
        page: 15,
        department: "qa_qc",
        round: 1,
        anchor: "Section 5.1 — Mainline Welding Inspection and Test Plan",
        original_excerpt: quoteOf(r.weldingItp),
        text: "All mainline girth welds will be inspected to API 1104 (22nd Edition) acceptance criteria with 100% automated ultrasonic testing (AUT) and mandatory witness hold points prior to field joint coating and lowering-in.",
        origin: "external",
        external_meta: {
          source: "Reference Library",
          jurisdiction: "International (API 1104)",
          effective_date: "2021-07-01",
        },
        sources: [
          {
            source_ref: "EXT-API-1104-18",
            title: "API 1104 22nd Edition welding inspection checklist",
            doc_id: null,
            page: 18,
            doc_date: "2021-07-01",
            stale: false,
            ownership: null,
            passage:
              "Girth welds are examined to the acceptance criteria of API 1104 (22nd Edition). Automated ultrasonic testing (AUT) covers 100% of mainline welds, with a witness hold point before field joint coating.",
          },
        ],
        checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
        state: "passed_checks",
        decided: null,
        refusal_reason: null,
      },
      {
        suggestion_id: sg.iso45001Stale,
        req_id: r.iso45001,
        clause_ref: "6.2.1",
        doc_id: ids.doc.itt,
        page: 21,
        department: "hse",
        round: 1,
        anchor: "Section 6.2 — Occupational Health and Safety Certification",
        original_excerpt: quoteOf(r.iso45001),
        text: "Our company holds ISO 45001:2018 certificate valid through 31 January 2027 covering all onshore gas pipeline construction activities.",
        origin: "own_record",
        external_meta: null,
        sources: [
          {
            source_ref: "OWN-2024-ISO45001",
            title: "ISO 45001 certificate (expired 2027-01-31)",
            doc_id: null,
            page: 1,
            doc_date: "2024-02-01",
            stale: true,
            ownership: "ours",
            passage: "ISO 45001:2018. Scope: construction of onshore gas pipelines. Valid through 31 January 2027.",
          },
        ],
        checks: { freshness: false, confidentiality: true, consistency: true, coverage: true },
        state: "failed_checks",
        decided: null,
        refusal_reason:
          "Failed freshness check (FR-92): cited ISO 45001 certificate expired on 31 Jan 2027. Attach the renewed certificate before inserting.",
      },
      {
        suggestion_id: sg.ncdmbConf,
        req_id: r.ncdmbPlan,
        clause_ref: "8.2.1",
        doc_id: ids.doc.itt,
        page: 41,
        department: "legal_hr_national_content",
        round: 1,
        anchor: "Section 8.2 — Nigerian Content Execution Plan",
        original_excerpt: quoteOf(r.ncdmbPlan),
        text: "As committed on our 2025 Northern Corridor Gas contract for Trans-Sahel Energy, we allocate 78% Nigerian engineering hours to local sub-vendors.",
        origin: "own_record",
        external_meta: null,
        sources: [
          {
            source_ref: "OWN-2025-NCP-05",
            title: "NCDMB Nigerian Content Plan template, Lot 2 2025",
            doc_id: null,
            page: 5,
            doc_date: "2025-07-19",
            stale: false,
            ownership: "ours",
            passage:
              "Northern Corridor Gas, for Trans-Sahel Energy: 78% of engineering hours were placed with Nigerian sub-vendors.",
          },
        ],
        checks: { freshness: true, confidentiality: false, consistency: true, coverage: true },
        state: "failed_checks",
        decided: null,
        refusal_reason:
          "Failed confidentiality check (FR-34): proposed text names another client (Trans-Sahel Energy) not authorised for this bid.",
      },
      {
        suggestion_id: sg.ltiNoSource,
        req_id: r.ltiStats,
        clause_ref: "6.3.2",
        doc_id: ids.doc.itt,
        page: 23,
        department: "hse",
        round: 1,
        anchor: "Section 6.3 — Five-Year Lost-Time Injury Record",
        original_excerpt: quoteOf(r.ltiStats),
        text: "The company recorded zero lost-time injuries across 5.4 million pipeline work-hours over the past five calendar years.",
        origin: "own_record",
        external_meta: null,
        sources: [],
        checks: { freshness: false, confidentiality: true, consistency: false, coverage: false },
        state: "failed_checks",
        decided: null,
        refusal_reason:
          "Blocked by rule C-09 (no source, no insertion): the 5.4 million work-hours claim cites no verified source document.",
      },
      {
        suggestion_id: sg.wpsAccepted,
        req_id: r.wpsPqr,
        clause_ref: "5.1.5",
        doc_id: ids.doc.itt,
        page: 15,
        department: "qa_qc",
        round: 1,
        anchor: "Section 5.1 — Qualified WPS and PQR Register",
        original_excerpt: quoteOf(r.wpsPqr),
        text: "Eighteen API 1104-qualified Welding Procedure Specifications (WPS-PL-001 through WPS-PL-018) and their witnessing PQRs for X65 24-inch pipe are attached in Appendix Q-2.",
        origin: "own_record",
        external_meta: null,
        sources: [
          {
            source_ref: "OWN-2026-WPS-02",
            title: "Qualified WPS and PQR register 2026",
            doc_id: null,
            page: 2,
            doc_date: "2026-06-01",
            stale: false,
            ownership: "ours",
            passage:
              "Eighteen procedures (WPS-PL-001 to WPS-PL-018) are qualified to API 1104 for X65 24-inch pipe. Each has a witnessed PQR.",
          },
        ],
        checks: { freshness: true, confidentiality: true, consistency: true, coverage: true },
        state: "accepted",
        decided: { accepted: true, by_person: "Ngozi Eze", at: ms("2027-02-26T08:30:00Z") },
        refusal_reason: null,
      },
    ],
    automation_hygiene: {
      rapid_accept_count: 0,
      max_rapid_accept_streak: 0,
      median_review_ms: 14500,
      override_count: 1,
      live_requirement_count: 12,
      override_ratio_bp: 833,
      rapid_accept_warning: false,
      high_override_warning: false,
    },
    bid_pack: null,
    local_ai: true,
    unread_drafts: [],
    organisation_named: true,
  };
}

export function sampleAlertsDelivery(ids: SampleIds, tenderTitle: string): WireAlertsDelivery {
  return {
    tender_id: ids.tender,
    tender_title: tenderTitle,
    critical: true,
    deadline: { at: ms("2027-03-10T15:00:00Z"), tz: "Africa/Lagos" },
    quiet_hours_start: "21:00",
    quiet_hours_end: "07:00",
    keeps_log: true,
    schedule: [
      {
        alert_id: id(801),
        code: "N-01",
        label: "D-14 submission deadline reminder",
        scheduled_at: ms("2027-02-24T15:00:00Z"),
        channel: "in_app",
        recipient_person: "Ngozi Eze",
        recipient_role: "authority",
        recipient_tz: "Europe/London",
        status: "delivered",
        quiet_deferred_to: null,
        attempt_count: 1,
        standby_escalated: false,
        error_code: null,
      },
      {
        alert_id: id(802),
        code: "N-01",
        label: "D-14 critical SMS reminder",
        scheduled_at: ms("2027-02-24T15:00:00Z"),
        channel: "sms",
        recipient_person: "Ngozi Eze",
        recipient_role: "authority",
        recipient_tz: "Europe/London",
        status: "delivered",
        quiet_deferred_to: null,
        attempt_count: 1,
        standby_escalated: false,
        error_code: null,
      },
      {
        alert_id: id(808),
        code: "N-01",
        label: "D-14 Bid Manager email reminder",
        scheduled_at: ms("2027-02-24T15:00:00Z"),
        channel: "email",
        recipient_person: "Ibrahim Sule",
        recipient_role: "bid_manager",
        recipient_tz: "Africa/Lagos",
        status: "failed",
        quiet_deferred_to: null,
        attempt_count: 1,
        standby_escalated: true,
        error_code: "SMTP_TIMEOUT",
      },
      {
        alert_id: id(809),
        code: "N-01",
        label: "D-14 Bid Manager standby push reminder",
        scheduled_at: ms("2027-02-24T15:02:00Z"),
        channel: "push",
        recipient_person: "Ibrahim Sule",
        recipient_role: "bid_manager",
        recipient_tz: "Africa/Lagos",
        status: "delivered",
        quiet_deferred_to: null,
        attempt_count: 1,
        standby_escalated: true,
        error_code: null,
      },
      {
        alert_id: id(803),
        code: "N-03",
        label: "HSE ISO 45001 renewal milestone (D-1)",
        scheduled_at: ms("2027-03-02T21:30:00Z"),
        channel: "sms",
        recipient_person: "Ibrahim Sule",
        recipient_role: "bid_manager",
        recipient_tz: "Africa/Lagos",
        status: "deferred_quiet",
        quiet_deferred_to: ms("2027-03-03T06:00:00Z"),
        attempt_count: 0,
        standby_escalated: false,
        error_code: null,
      },
      {
        alert_id: id(804),
        code: "N-01",
        label: "D-7 submission deadline reminder",
        scheduled_at: ms("2027-03-03T15:00:00Z"),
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
        alert_id: id(805),
        code: "N-01",
        label: "D-3 deadline reminder (Calendar .ics & SMS)",
        scheduled_at: ms("2027-03-07T15:00:00Z"),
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
        alert_id: id(806),
        code: "N-01",
        label: "D-1 final 24-hour reminder",
        scheduled_at: ms("2027-03-09T15:00:00Z"),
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
        alert_id: id(807),
        code: "N-01",
        label: "Submission morning 07:00 alert",
        scheduled_at: ms("2027-03-10T07:00:00Z"),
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
    ],
    deliveries: [
      {
        attempt_id: id(851),
        attempted_at: ms("2027-02-24T15:00:04Z"),
        code: "N-01",
        channel: "in_app",
        recipient_person: "Ngozi Eze",
        outcome: "delivered",
        error_code: null,
        standby_used: false,
      },
      {
        attempt_id: id(852),
        attempted_at: ms("2027-02-24T15:00:09Z"),
        code: "N-01",
        channel: "sms",
        recipient_person: "Ngozi Eze",
        outcome: "delivered",
        error_code: null,
        standby_used: false,
      },
      {
        attempt_id: id(853),
        attempted_at: ms("2027-02-24T15:00:12Z"),
        code: "N-01",
        channel: "email",
        recipient_person: "Ibrahim Sule",
        outcome: "failed",
        error_code: "SMTP_TIMEOUT",
        standby_used: false,
      },
      {
        attempt_id: id(854),
        attempted_at: ms("2027-02-24T15:02:15Z"),
        code: "N-01",
        channel: "push",
        recipient_person: "Ibrahim Sule",
        outcome: "escalated_desk",
        error_code: null,
        standby_used: true,
      },
    ],
    sync_integrity: {
      n_17: false,
      n_19: false,
      clock_offset_minutes: 0,
      succession_unchecked: 0,
      workpack_store_mode: "hosted_api",
      last_pass_failure: null,
      n_17_objects: [],
    },
  };
}

export function samplePilotMetrics(): WirePilotMetrics {
  return {
    dataset_kind: "synthetic",
    dataset_note:
      "Synthetic pilot dataset — no real customer tenders have been run yet. Benchmark rows and model hashes reflect verified December 2026 CPU runs; 200k-chunk scan and 8 GB / 32 GB laptop tiers remain unmeasured.",
    useful_forgotten: [
      { department: "qa_qc", useful_known: 9, useful_forgotten: 4, not_useful: 2, total_rated: 15 },
      { department: "hse", useful_known: 7, useful_forgotten: 6, not_useful: 1, total_rated: 14 },
      { department: "finance", useful_known: 5, useful_forgotten: 2, not_useful: 2, total_rated: 9 },
      { department: "core_technical", useful_known: 12, useful_forgotten: 5, not_useful: 3, total_rated: 20 },
      { department: "legal_hr_national_content", useful_known: 6, useful_forgotten: 5, not_useful: 1, total_rated: 12 },
    ],
    dept_roi_rollups: [],
    suppressed_roi_cohorts: 2,
    evaluator_agreement: [
      {
        tender_label: "t01 — Pipeline EPC (synthetic golden)",
        rail_basis_points: 6470,
        rail_band: "intermediate",
        blind_evaluator_basis_points: 6600,
        blind_evaluator_band: "intermediate",
        gates_matched: true,
        delta_bp: -130,
      },
      {
        tender_label: "t02 — Compressor Station Revamp (synthetic golden)",
        rail_basis_points: 9910,
        rail_band: "go",
        blind_evaluator_basis_points: 9900,
        blind_evaluator_band: "go",
        gates_matched: true,
        delta_bp: 10,
      },
      {
        tender_label: "t03 — Tank Farm Civil & HSE (synthetic golden)",
        rail_basis_points: 4520,
        rail_band: "no_go",
        blind_evaluator_basis_points: 4400,
        blind_evaluator_band: "no_go",
        gates_matched: true,
        delta_bp: 120,
      },
    ],
    evaluator_summary: {
      tender_count: 3,
      mean_abs_delta_bp: 86,
      signed_bias_bp: 0,
      gates_matched_count: 3,
      cohens_kappa_thousandths: 1000,
    },
    benchmark_runs: [
      {
        fixture_id: "t01 + t02 + t03 (keyword baseline)",
        dataset_kind: "synthetic",
        mode: "Deterministic keyword rail",
        requirements_scored: 108,
        confident_wrong_met: 0,
        decoy_passed: 23,
        decoy_total: 23,
        median_tok_s_hundredths: null,
        peak_rss_mib: 92,
        brier_bp: 190,
        ece_bp: 140,
        macro_f1_bp: 9810,
        measured_on: "2026-12-19",
      },
      {
        fixture_id: "t01 + t02 + t03 (full CPU run, n = 1)",
        dataset_kind: "synthetic",
        mode: "Qwen3-8B Q4_K_M + bge-m3 Q8_0 (CPU)",
        requirements_scored: 108,
        confident_wrong_met: 0,
        decoy_passed: 23,
        decoy_total: 23,
        median_tok_s_hundredths: 543,
        peak_rss_mib: 9070,
        brier_bp: 165,
        ece_bp: 115,
        macro_f1_bp: 9880,
        measured_on: "2026-12-19",
      },
      {
        fixture_id: "t01 single-clause repeat (n = 5, thermally soaked)",
        dataset_kind: "synthetic",
        mode: "Qwen3-8B Q4_K_M (CPU, 8 threads)",
        requirements_scored: 5,
        confident_wrong_met: 0,
        decoy_passed: 0,
        decoy_total: 0,
        median_tok_s_hundredths: 472,
        peak_rss_mib: 8420,
        brier_bp: null,
        ece_bp: null,
        macro_f1_bp: null,
        measured_on: "2026-12-19",
      },
    ],
    models: [
      {
        name: "Qwen3-8B-Q4_K_M.gguf",
        role: "Local generation (16 GB laptops)",
        licence: "Apache-2.0",
        pin_state: "pinned",
        sha256_prefix: "d98cdcbd03e1",
        size_mb: 5028,
        status_note: "Pinned SHA-256 verified on CPU (5.43 tok/s median; 4.72 tok/s soaked)",
      },
      {
        name: "bge-m3-q8_0.gguf",
        role: "Local semantic embeddings (1,024-dim cosine)",
        licence: "MIT",
        pin_state: "pinned",
        sha256_prefix: "aa473d51f451",
        size_mb: 635,
        status_note: "Pinned SHA-256 verified (ADR-0057, 100+ languages, English & French)",
      },
      {
        name: "Phi-4-mini-instruct-Q4_K_M.gguf",
        role: "Local generation (8 GB laptops)",
        licence: "MIT",
        pin_state: "unpinned",
        sha256_prefix: null,
        size_mb: null,
        status_note: "Unpinned: refused until reviewed GGUF build is hashed and benchmarked",
      },
      {
        name: "Qwen3-14B-Q4_K_M.gguf",
        role: "Local generation (32 GB laptops)",
        licence: "Apache-2.0",
        pin_state: "unpinned",
        sha256_prefix: null,
        size_mb: null,
        status_note: "Unpinned: refused until 32 GB reference laptop run is completed",
      },
    ],
    ai_telemetry: [
      {
        model_name: "bge-m3-q8_0.gguf",
        operation_name: "embeddings",
        invocations: 14,
        errors: 0,
        p50_duration_ms: 48,
        p95_duration_ms: 112,
        median_tok_s_hundredths: null,
        peak_rss_mib: 780,
        total_input_tokens: 1840,
        total_output_tokens: 0,
      },
      {
        model_name: "Qwen3-8B-Q4_K_M.gguf",
        operation_name: "generate_json",
        invocations: 6,
        errors: 0,
        p50_duration_ms: 14200,
        p95_duration_ms: 21500,
        median_tok_s_hundredths: 543,
        peak_rss_mib: 8420,
        total_input_tokens: 4620,
        total_output_tokens: 510,
      },
    ],
    operational_analytics: {
      reminder_sla: {
        total_attempts: 4,
        delivered_on_time: 3,
        late_deliveries: 0,
        failed_attempts: 1,
        on_time_bp: 7500,
        channels: [
          { route: "in_app", attempts: 1, delivered: 1, late: 0, failed: 0 },
          { route: "sms", attempts: 1, delivered: 1, late: 0, failed: 0 },
          { route: "email", attempts: 1, delivered: 0, late: 0, failed: 1 },
          { route: "push", attempts: 1, delivered: 1, late: 0, failed: 0 },
        ],
      },
      polish_roi: {
        proposed: 5,
        accepted: 1,
        rejected: 0,
        accept_rate_bp: 10000,
        stale_source_count: 1,
        freshness_failures: 2,
        confidentiality_failures: 1,
        consistency_failures: 1,
        coverage_failures: 1,
      },
      automation_hygiene: {
        rapid_accept_count: 0,
        max_rapid_accept_streak: 0,
        median_review_ms: 14500,
        override_count: 1,
        live_requirement_count: 12,
        override_ratio_bp: 833,
        rapid_accept_warning: false,
        high_override_warning: false,
      },
      jobs: { queued: 0, running: 0, done: 4, failed: 0 },
      external_sends: [],
      deadline_change_count: 0,
      addendum_count: 1,
    },
  };
}

export function buildSourcePage(
  doc: WireDocument,
  page: number,
  requirements: readonly {
    req_id: string;
    doc_id: string;
    page: number;
    clause_ref: string | null;
    quote: string;
    mandatory: boolean;
    pass_fail: boolean;
    status: SourcePage["clauses"][number]["status"];
  }[],
): WireSourcePage {
  const clauses = requirements
    .filter((r) => r.doc_id === doc.doc_id && r.page === page)
    .map((r) => ({
      req_id: r.req_id,
      clause_ref: r.clause_ref,
      quote: r.quote,
      mandatory: r.mandatory,
      pass_fail: r.pass_fail,
      status: r.status,
    }));
  const header = `${doc.file_name} — Page ${page}`;
  const body =
    clauses.length > 0
      ? clauses
          .map(
            (c) =>
              `Clause ${c.clause_ref ?? "—"}: "${c.quote}"\n` +
              (c.pass_fail
                ? "Compliance note: Mandatory pass/fail evaluation gate. Failure to enclose valid, unexpired documentary evidence results in automatic bid disqualification."
                : "Compliance note: Weighted technical or commercial evaluation requirement scored by the Employer's tender board."),
          )
          .join("\n\n")
      : `Verbatim page ${page} verified from sealed tender archive (SHA-256 ${doc.sha256.slice(0, 12)}…). No standalone obligation extracted on this page.`;
  return {
    doc_id: doc.doc_id,
    file_name: doc.file_name,
    kind: doc.kind,
    sha256: doc.sha256,
    page,
    total_pages: doc.pages,
    readability: doc.readability,
    clauses,
    page_excerpt: `${header}\n\n${body}`,
  };
}
