// Stand-in for the command bindings tauri-specta generates from the Rust commands in
// apps/desktop/src-tauri. The generated file replaces this module and is never edited by hand.
// It is the only place allowed to reach the core: a lint rule bans importing @tauri-apps/api
// or calling invoke( anywhere else. Every reply is parsed before the interface sees it.
import { z } from "zod";
import {
  AlertsDelivery,
  AppLockStatus,
  AuditLogJson,
  AuthorityDesk,
  CalendarIcs,
  type CodeSymbols,
  CommandError,
  type DatasetKind,
  type DocId,
  type ErrorCode,
  type EvidenceForm,
  type ExportFormat,
  FinalPolish,
  HeritageScope,
  HeritageSearch,
  ImportScorecardsResult,
  IndexSummary,
  IngestResult,
  InterrogationAnswer,
  type LockAction,
  MatchRatingAck,
  ModeBStatus,
  OnlineDraftPreview,
  type OnlineDraftReason,
  OnlineDraftResult,
  OperationsOverview,
  type PageNo,
  PilotMetrics,
  type PlainDate,
  ReadinessDetail,
  type ReqId,
  type RequirementStatus,
  SectionDraft,
  SectionWorkspace,
  Session,
  type Sha256Hex,
  SignedAnalyticsBundle,
  SourcePage,
  type SuggestionId,
  SyncStatus,
  type TenderId,
  type TenderOutcome,
  ThisPc,
  type VersionId,
  WorkpackSummary,
  WorkpackSyncResult,
  WorkpacksOverview,
} from "./schema";

/** Sends one named command to the core and resolves with its raw JSON reply. */
export type Transport = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

export interface Api {
  session(): Promise<Session>;
  syncStatus(): Promise<SyncStatus>;
  authorityDesk(args: { tenderId: TenderId }): Promise<AuthorityDesk>;
  /** The section the signed-in key owns. The core decides which, so a lead cannot ask for another. */
  mySection(args: { tenderId: TenderId }): Promise<SectionWorkspace>;
  /** Opens a tender document at a page and returns its verified display view. Never carries a path. */
  openSource(args: { docId: DocId; page: PageNo }): Promise<SourcePage>;
  thisPc(): Promise<ThisPc>;
  pinAuthority(args: { directory: ArrayBuffer; fingerprintCode: CodeSymbols }): Promise<void>;
  readinessDetail(args: { tenderId: TenderId }): Promise<ReadinessDetail>;
  finalPolish(args: { tenderId: TenderId }): Promise<FinalPolish>;
  decideSuggestion(args: { tenderId: TenderId; suggestionId: SuggestionId; accepted: boolean }): Promise<FinalPolish>;
  releaseBid(args: { tenderId: TenderId }): Promise<FinalPolish>;
  alertsDelivery(args: { tenderId: TenderId }): Promise<AlertsDelivery>;
  pilotMetrics(args: { tenderId: TenderId }): Promise<PilotMetrics>;
  heritageSearch(args: { tenderId: TenderId; query: string }): Promise<HeritageSearch>;
  updateRequirementStatus(args: {
    tenderId: TenderId;
    reqId: ReqId;
    status: RequirementStatus;
  }): Promise<SectionWorkspace>;
  attachEvidence(args: {
    tenderId: TenderId;
    reqId: ReqId;
    contentHash: Sha256Hex;
    form: EvidenceForm;
    docDate: PlainDate | null;
    expiresOn: PlainDate | null;
  }): Promise<SectionWorkspace>;
  logMissingItem(args: {
    tenderId: TenderId;
    reqId: ReqId;
    brief: string;
    dueDate: PlainDate | null;
  }): Promise<SectionWorkspace>;
  setSectionPublishable(args: { tenderId: TenderId; publishable: boolean }): Promise<SectionWorkspace>;
  operationsOverview(args: { tenderId: TenderId }): Promise<OperationsOverview>;
  confirmOrChangeDeadline(args: {
    tenderId: TenderId;
    deadlineMs: number;
    tz: string;
    submissionMethod: string;
  }): Promise<OperationsOverview>;
  interrogateTender(args: { tenderId: TenderId; question: string }): Promise<InterrogationAnswer>;
  exportCalendarIcs(args: { tenderId: TenderId }): Promise<string>;
  exportAuditLog(): Promise<string>;
  saveHeritageFolder(args: { folderPath: string; allow: boolean }): Promise<HeritageScope[]>;
  runHeritageIndex(): Promise<IndexSummary>;
  recordOutcome(args: {
    tenderId: TenderId;
    outcome: TenderOutcome;
    debrief: string;
    baselineHours: number;
    actualHours: number;
    contractValueBand?: string | null;
    currency?: string | null;
    lossReasonCode?: string | null;
  }): Promise<OperationsOverview>;
  toggleCriticalFlag(args: { tenderId: TenderId; critical: boolean }): Promise<OperationsOverview>;
  appLockAction(args: {
    action: LockAction;
    passcode: string | null;
    timeoutMinutes: number | null;
  }): Promise<AppLockStatus>;
  ingestDocumentText(args: {
    tenderId: TenderId;
    fileName: string;
    amends: DocId | null;
    text: string;
  }): Promise<IngestResult>;
  overrideRequirement(args: {
    tenderId: TenderId;
    reqId: ReqId;
    status: RequirementStatus;
    reason: string;
  }): Promise<OperationsOverview>;
  rateHeritageMatch(args: {
    tenderId: TenderId;
    contentHash: Sha256Hex;
    useful: boolean;
    forgotten: boolean;
  }): Promise<MatchRatingAck>;
  importEvaluatorScorecards(args: { format: ExportFormat; payload: string }): Promise<ImportScorecardsResult>;
  importEvalReport(args: {
    tenderId: TenderId;
    payload: string;
    datasetKind: DatasetKind;
    mode: string;
    measuredOn: PlainDate;
    medianToksHundredths: number | null;
    peakRssMib: number | null;
  }): Promise<PilotMetrics>;
  exportAnalyticsBundle(args: { tenderId: TenderId; format: ExportFormat }): Promise<SignedAnalyticsBundle>;
  modeBStatus(): Promise<ModeBStatus>;
  configureModeB(args: {
    modeALock: boolean;
    providerName: string | null;
    baseUrl: string | null;
    model: string | null;
    apiKey: string | null;
    contractVerified: boolean;
  }): Promise<ModeBStatus>;
  previewOnlineDraft(args: {
    tenderId: TenderId;
    reqId: ReqId;
    reason: OnlineDraftReason;
    priorDraft: string | null;
    guidance: string | null;
  }): Promise<OnlineDraftPreview>;
  generateOnlineDraft(args: {
    tenderId: TenderId;
    reqId: ReqId;
    reason: OnlineDraftReason;
    redactedExcerpt: string;
    expectedExcerptHash: Sha256Hex;
    redactions: number;
    previewConfirmed: boolean;
    saveAsSuggestion: boolean;
  }): Promise<OnlineDraftResult>;
  listWorkpacks(): Promise<WorkpacksOverview>;
  syncWorkpack(): Promise<WorkpackSyncResult>;
  publishSectionVersion(args: { tenderId: TenderId; contentBase64: string }): Promise<SectionWorkspace>;
  downloadSectionVersion(args: { tenderId: TenderId; versionId: VersionId }): Promise<SectionDraft>;
  createWorkpack(args: {
    title: string;
    buyer: string | null;
    referenceNo: string | null;
    jurisdiction: string | null;
  }): Promise<WorkpackSummary>;
  joinWorkpack(args: { tenderId: TenderId }): Promise<WorkpackSummary>;
}

export class ContractError extends Error {
  constructor(
    readonly command: string,
    readonly issues: readonly z.core.$ZodIssue[],
  ) {
    super(`The reply to ${command} did not match the contract`);
  }
}

export class CoreRefusal extends Error {
  constructor(
    readonly command: string,
    readonly code: ErrorCode,
  ) {
    super(`The core refused ${command}: ${code}`);
  }
}

async function call<S extends z.ZodType>(
  transport: Transport,
  schema: S,
  command: string,
  args?: Record<string, unknown>,
): Promise<z.infer<S>> {
  const parsed = schema.safeParse(await transport(command, args));
  if (!parsed.success) throw new ContractError(command, parsed.error.issues);
  return parsed.data;
}

export function createApi(raw: Transport): Api {
  const transport: Transport = (command, args) =>
    raw(command, args).catch((error: unknown) => {
      const refusal = CommandError.safeParse(error);
      throw refusal.success ? new CoreRefusal(command, refusal.data.code) : error;
    });
  return {
    session: () => call(transport, Session, "session"),
    syncStatus: () => call(transport, SyncStatus, "sync_status"),
    authorityDesk: (args) => call(transport, AuthorityDesk, "authority_desk", args),
    mySection: (args) => call(transport, SectionWorkspace, "my_section", args),
    openSource: (args) => call(transport, SourcePage, "open_source", args),
    thisPc: () => call(transport, ThisPc, "this_pc"),
    pinAuthority: async ({ directory, fingerprintCode }) => {
      await transport("pin_authority", { directory: Array.from(new Uint8Array(directory)), fingerprintCode });
    },
    readinessDetail: (args) => call(transport, ReadinessDetail, "readiness_detail", args),
    finalPolish: (args) => call(transport, FinalPolish, "final_polish", args),
    decideSuggestion: (args) => call(transport, FinalPolish, "decide_suggestion", args),
    releaseBid: (args) => call(transport, FinalPolish, "release_bid", args),
    alertsDelivery: (args) => call(transport, AlertsDelivery, "alerts_delivery", args),
    pilotMetrics: (args) => call(transport, PilotMetrics, "pilot_metrics", args),
    heritageSearch: (args) => call(transport, HeritageSearch, "heritage_search", args),
    updateRequirementStatus: (args) => call(transport, SectionWorkspace, "update_requirement_status", args),
    attachEvidence: (args) => call(transport, SectionWorkspace, "attach_evidence", args),
    logMissingItem: (args) => call(transport, SectionWorkspace, "log_missing_item", args),
    setSectionPublishable: (args) => call(transport, SectionWorkspace, "set_section_publishable", args),
    operationsOverview: (args) => call(transport, OperationsOverview, "operations_overview", args),
    confirmOrChangeDeadline: (args) => call(transport, OperationsOverview, "confirm_or_change_deadline", args),
    interrogateTender: (args) => call(transport, InterrogationAnswer, "interrogate_tender", args),
    exportCalendarIcs: (args) => call(transport, CalendarIcs, "export_calendar_ics", args),
    exportAuditLog: () => call(transport, AuditLogJson, "export_audit_log"),
    saveHeritageFolder: (args) => call(transport, z.array(HeritageScope), "save_heritage_folder", args),
    runHeritageIndex: () => call(transport, IndexSummary, "run_heritage_index"),
    recordOutcome: (args) =>
      call(transport, OperationsOverview, "record_outcome", {
        tenderId: args.tenderId,
        outcome: args.outcome,
        debrief: args.debrief,
        baselineHours: args.baselineHours,
        actualHours: args.actualHours,
        contractValueBand: args.contractValueBand ?? null,
        currency: args.currency ?? null,
        lossReasonCode: args.lossReasonCode ?? null,
      }),
    toggleCriticalFlag: (args) => call(transport, OperationsOverview, "toggle_critical_flag", args),
    appLockAction: (args) => call(transport, AppLockStatus, "app_lock_action", args),
    ingestDocumentText: (args) => call(transport, IngestResult, "ingest_document_text", args),
    overrideRequirement: (args) => call(transport, OperationsOverview, "override_requirement", args),
    rateHeritageMatch: (args) => call(transport, MatchRatingAck, "rate_heritage_match", args),
    importEvaluatorScorecards: (args) => call(transport, ImportScorecardsResult, "import_evaluator_scorecards", args),
    importEvalReport: (args) => call(transport, PilotMetrics, "import_eval_report", args),
    exportAnalyticsBundle: (args) => call(transport, SignedAnalyticsBundle, "export_analytics_bundle", args),
    modeBStatus: () => call(transport, ModeBStatus, "mode_b_status"),
    configureModeB: (args) => call(transport, ModeBStatus, "configure_mode_b", args),
    previewOnlineDraft: (args) => call(transport, OnlineDraftPreview, "preview_online_draft", args),
    generateOnlineDraft: (args) => call(transport, OnlineDraftResult, "generate_online_draft", args),
    listWorkpacks: () => call(transport, WorkpacksOverview, "list_workpacks"),
    syncWorkpack: () => call(transport, WorkpackSyncResult, "sync_workpack"),
    publishSectionVersion: (args) => call(transport, SectionWorkspace, "publish_section_version", args),
    downloadSectionVersion: (args) => call(transport, SectionDraft, "download_section_version", args),
    createWorkpack: (args) => call(transport, WorkpackSummary, "create_workpack", args),
    joinWorkpack: (args) => call(transport, WorkpackSummary, "join_workpack", args),
  };
}
