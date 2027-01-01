// Stand-in for the command bindings tauri-specta generates from the Rust commands in
// apps/desktop/src-tauri. The generated file replaces this module and is never edited by hand.
// It is the only place allowed to reach the core: a lint rule bans importing @tauri-apps/api
// or calling invoke( anywhere else. Every reply is parsed before the interface sees it.
import { z } from "zod";
import {
  AlertsDelivery,
  AppLockStatus,
  type ApprovalId,
  AuditLogJson,
  AuthorityDesk,
  AuthorityStatus,
  BidPackSaved,
  type Binding,
  BlindSheet,
  CalendarIcs,
  CeremonyAck,
  ChangeTrace,
  ChosenFile,
  type CodeSymbols,
  CommandError,
  type Counting,
  type DatasetKind,
  type Department,
  DiagnosticLog,
  DirectoryView,
  type DocId,
  type Doubt,
  type DoubtId,
  type ErrorCode,
  type Evaluator,
  type EvidenceForm,
  type ExportFormat,
  FinalPolish,
  FingerprintCode,
  HandedOver,
  HeritageFolders,
  HeritageScope,
  HeritageSearch,
  type InAppAlert,
  InAppAlertList,
  IndexSummary,
  IngestResult,
  InstalledLibrary,
  InterrogationAnswer,
  KeyChange,
  type KeyId,
  KeyRing,
  KitInForce,
  LayoutCheck,
  Licence,
  type LockAction,
  type LossReason,
  MailHit,
  MatchRatingAck,
  type MilestoneId,
  MissingItem,
  type MissingItemId,
  ModeBStatus,
  type NormalizedBbox,
  NotificationRoutes,
  NotificationSettings,
  type OfferedPassage,
  OfferedPassages,
  OnlineDraftPreview,
  type OnlineDraftReason,
  OnlineDraftResult,
  OperationsOverview,
  OrganisationNames,
  type PageNo,
  PilotMetrics,
  type PlainDate,
  ProvenSet,
  QualityLearning,
  ReadinessDetail,
  Recovered,
  RecoveryKit,
  type ReleaseRule,
  type ReqId,
  type RequirementStatus,
  Reuse,
  SectionDraft,
  type SectionId,
  SectionOwners,
  SectionWorkspace,
  Session,
  type Sha256Hex,
  SignedAnalyticsBundle,
  SignedDirectory,
  SmsEnabled,
  SmsHealth,
  type SmsRouteKind,
  SourceCrop,
  SourcePage,
  StandbyPc,
  SuggestionDraft,
  type SuggestionId,
  SyncStatus,
  TakeOverProposal,
  type TenderId,
  type TenderOutcome,
  ThisPc,
  UpdateOffer,
  type UtcMillis,
  type VersionId,
  WinDraft,
  WinningHistory,
  WorkPackPlace,
  WorkpackSummary,
  WorkpackSyncResult,
  WorkpacksOverview,
} from "./schema";

/** Sends one named command to the core and resolves with its raw JSON reply. */
export type Transport = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

/** A bid that was decided before the app was in use. */
interface PastTender {
  /** The entry that this one replaces, with every field of it. */
  corrects: TenderId | null;
  title: string;
  outcome: "won" | "lost";
  buyer: string | null;
  contractValueBand: string | null;
  lostBecause: LossReason | null;
  debrief: string;
}

/** One section, named by its department, and the key it is given to. */
export interface SectionOwner {
  department: Department;
  keyId: KeyId;
}

export interface Api {
  session(): Promise<Session>;
  syncStatus(): Promise<SyncStatus>;
  authorityDesk(args: { tenderId: TenderId }): Promise<AuthorityDesk>;
  /** The section the signed-in key owns. The core decides which, so a lead cannot ask for another. */
  /** One of the signed-in key's own sections. With no `sectionId` it is the first. */
  mySection(args: { tenderId: TenderId; sectionId: SectionId | null }): Promise<SectionWorkspace>;
  myInAppAlerts(args: { tenderId: TenderId }): Promise<InAppAlert[]>;
  /** Opens a tender document at a page and returns its verified display view. Never carries a path. */
  openSource(args: { docId: DocId; page: PageNo }): Promise<SourcePage>;
  /** Renders a bounded local PNG crop for an Authority or Bid Manager (C-11, C-19). */
  renderSourceCrop(args: {
    docId: DocId;
    page: PageNo;
    bbox: NormalizedBbox;
    maxWidth: number | null;
  }): Promise<SourceCrop>;
  thisPc(): Promise<ThisPc>;
  pinAuthority(args: { directory: ArrayBuffer; fingerprintCode: CodeSymbols }): Promise<void>;
  confirmRepin(args: { directory: ArrayBuffer; fingerprintCode: CodeSymbols }): Promise<void>;
  /** Makes a recovery kit for an organisation this PC has not started yet. Each call makes another. */
  firstRecoveryKit(): Promise<RecoveryKit>;
  /** Makes this PC the Authority of a new organisation, once two shares of its kit are typed back. */
  startOrganisation(args: { person: string; firstShare: string; secondShare: string }): Promise<void>;
  workPackPlace(): Promise<WorkPackPlace>;
  /** Opens the folder picker. Resolves to null when the person cancels it. */
  chooseWorkPackFolder(): Promise<WorkPackPlace | null>;
  readinessDetail(args: { tenderId: TenderId }): Promise<ReadinessDetail>;
  finalPolish(args: { tenderId: TenderId }): Promise<FinalPolish>;
  /** The core refuses an acceptance without a reason. */
  decideSuggestion(args: {
    tenderId: TenderId;
    suggestionId: SuggestionId;
    accepted: boolean;
    reason: string;
  }): Promise<FinalPolish>;
  /** Who changed what by hand, why, on what source, and what the lead had written. */
  changeTrace(args: { tenderId: TenderId }): Promise<ChangeTrace>;
  /** Asks the local model for one suggestion. The reply can take minutes on a PC without a GPU. */
  draftSuggestion(args: { tenderId: TenderId; reqId: ReqId }): Promise<SuggestionDraft>;
  takeBackSuggestion(args: { tenderId: TenderId; suggestionId: SuggestionId }): Promise<FinalPolish>;
  releaseBid(args: { tenderId: TenderId }): Promise<FinalPolish>;
  /** The owner's answer to the release they looked at. `accepted: false` sends it back and opens the tender again. */
  reviewRelease(args: {
    tenderId: TenderId;
    sectionId: SectionId;
    approvalId: ApprovalId;
    accepted: boolean;
  }): Promise<SectionWorkspace>;
  /** Asks where to save the released bid. Null when the person closed the dialog. */
  saveBidPack(args: { tenderId: TenderId }): Promise<BidPackSaved | null>;
  alertsDelivery(args: { tenderId: TenderId }): Promise<AlertsDelivery>;
  notificationSettings(): Promise<NotificationSettings>;
  saveNotificationSettings(args: {
    email: string | null;
    pushEndpoint: string | null;
    smsNumber: string | null;
    timeZone: string;
    bidManager: boolean;
  }): Promise<NotificationSettings>;
  pilotMetrics(args: { tenderId: TenderId }): Promise<PilotMetrics>;
  heritageSearch(args: { tenderId: TenderId; query: string }): Promise<HeritageSearch>;
  /** What the Bid Manager offers to the Authority. A lead may not ask. */
  offeredPassages(args: { tenderId: TenderId }): Promise<OfferedPassages>;
  offerPassage(args: {
    tenderId: TenderId;
    reqId: ReqId;
    contentHash: string;
    passageHash: string;
    note: string | null;
  }): Promise<OfferedPassages>;
  withdrawOffer(args: { tenderId: TenderId; offerId: OfferedPassage["offer_id"] }): Promise<OfferedPassages>;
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
  /** Notes that somebody has asked for the item. */
  requestMissingItem(args: { tenderId: TenderId; itemId: MissingItemId }): Promise<MissingItem>;
  /** The Authority closes the item without the document. The requirement keeps its status. */
  waiveMissingItem(args: { tenderId: TenderId; itemId: MissingItemId; reason: string }): Promise<MissingItem>;
  /** What the first owner claimed and attached does not follow the requirement. */
  moveRequirement(args: { tenderId: TenderId; reqId: ReqId; toSectionId: SectionId }): Promise<AuthorityDesk>;
  /** Null sets a new milestone. */
  setMilestone(args: {
    tenderId: TenderId;
    milestoneId: MilestoneId | null;
    name: string;
    dueMs: UtcMillis;
  }): Promise<ReadinessDetail>;
  logMissingItem(args: { tenderId: TenderId; reqId: ReqId; brief: string }): Promise<SectionWorkspace>;
  setSectionPublishable(args: {
    tenderId: TenderId;
    sectionId: SectionId;
    publishable: boolean;
  }): Promise<SectionWorkspace>;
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
  heritageFolders(): Promise<HeritageFolders>;
  saveHeritageFolder(args: { allow: boolean }): Promise<HeritageScope[] | null>;
  removeHeritageFolder(args: { scopeId: string }): Promise<HeritageScope[]>;
  runHeritageIndex(): Promise<IndexSummary>;
  recordOutcome(args: {
    tenderId: TenderId;
    outcome: TenderOutcome;
    debrief: string;
    baselineHours: number;
    actualHours: number;
    contractValueBand?: string | null;
    currency?: string | null;
    lostBecause?: LossReason | null;
  }): Promise<OperationsOverview>;
  toggleCriticalFlag(args: { tenderId: TenderId; critical: boolean }): Promise<OperationsOverview>;
  appLockAction(args: {
    action: LockAction;
    passcode: string | null;
    timeoutMinutes: number | null;
  }): Promise<AppLockStatus>;
  /** Opens the file selection. The answer is empty when the user cancels. */
  chooseTenderFiles(): Promise<ChosenFile[]>;
  /** Reads one chosen file, once. An addendum names the main document that it changes. */
  ingestTenderFile(args: { tenderId: TenderId; fileNo: number; amends: DocId | null }): Promise<IngestResult>;
  setBidRules(args: {
    tenderId: TenderId;
    rule: ReleaseRule["kind"];
    /** The least score of that rule, in basis points. */
    leastBp: number;
    components: readonly string[];
  }): Promise<AuthorityDesk>;
  ruleOnGate(args: { tenderId: TenderId; reqId: ReqId; isGate: boolean; reason: string }): Promise<AuthorityDesk>;
  ruleOnCounting(args: {
    tenderId: TenderId;
    reqId: ReqId;
    counting: Counting;
    reason: string;
  }): Promise<AuthorityDesk>;
  /** `acceptedAt` names a text of the last release; without it the doubt is about the requirement as it was read. */
  raiseDoubt(args: {
    tenderId: TenderId;
    reqId: ReqId;
    acceptedAt: UtcMillis | null;
    kind: Doubt["kind"];
    note: string;
  }): Promise<AuthorityDesk>;
  settleDoubt(args: {
    tenderId: TenderId;
    doubtId: DoubtId;
    outcome: "stands" | "corrected" | "struck";
    quote: string | null;
    binding: Binding | null;
    reason: string;
  }): Promise<AuthorityDesk>;
  overrideRequirement(args: {
    tenderId: TenderId;
    reqId: ReqId;
    status: RequirementStatus;
    reason: string;
  }): Promise<OperationsOverview>;
  /** Allows a file with the warnings that the person was shown, or holds it back again. */
  allowReuse(args: {
    contentHash: Sha256Hex;
    flags: Reuse["allowed"]["flags"];
    clients: string[];
    isAllowed: boolean;
  }): Promise<Reuse>;
  rateHeritageMatch(args: {
    tenderId: TenderId;
    sectionId: SectionId;
    contentHash: Sha256Hex;
    useful: boolean;
    forgotten: boolean;
  }): Promise<MatchRatingAck>;
  /** Asks where to save the pack of one evaluator. Null when the person closed the dialog. */
  saveBlindPack(args: {
    tenderId: TenderId;
    evaluator: Evaluator;
    agreedGapBp: number;
    language: "en" | "fr";
  }): Promise<BidPackSaved | null>;
  /** Asks for a score sheet that came back. Null when the person closed the dialog. */
  readBlindSheet(args: { tenderId: TenderId }): Promise<BlindSheet | null>;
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
  publishSectionVersion(args: {
    tenderId: TenderId;
    sectionId: SectionId;
    contentBase64: string;
  }): Promise<SectionWorkspace>;
  downloadSectionVersion(args: { tenderId: TenderId; versionId: VersionId }): Promise<SectionDraft>;
  createWorkpack(args: {
    title: string;
    buyer: string | null;
    referenceNo: string | null;
    jurisdiction: string | null;
    owners: SectionOwner[];
  }): Promise<WorkpackSummary>;
  /** Who owns each section of a tender. With no tender, who would own those of a new one. */
  sectionOwners(args: { tenderId: TenderId | null }): Promise<SectionOwners>;
  setSectionOwners(args: { tenderId: TenderId; owners: SectionOwner[] }): Promise<SectionOwners>;
  joinWorkpack(args: { tenderId: TenderId }): Promise<WorkpackSummary>;
  recoverKeys(args: {
    tenderId: TenderId;
    oldDirectory: ArrayBuffer;
    oldCode: string;
    firstShare: string;
    secondShare: string;
  }): Promise<Recovered>;
  /** Makes the next kit with two shares of the one in force, and changes nothing yet. */
  nextRecoveryKit(args: { firstShare: string; secondShare: string }): Promise<RecoveryKit>;
  /** Puts the next kit in force with two of its own shares. */
  changeRecoveryKit(args: { firstShare: string; secondShare: string }): Promise<KitInForce>;
  rewriteRecoveryGrants(): Promise<KitInForce>;
  takeOverProposal(args: {
    tenderId: TenderId;
    lost: string;
    lostAt: number;
    successor: string;
  }): Promise<TakeOverProposal>;
  takeOver(args: {
    tenderId: TenderId;
    keepCode: string;
    removed: string[];
    firstShare: string;
    secondShare: string;
  }): Promise<CeremonyAck>;
  rotateKey(args: { tenderId: TenderId; removed: string[] }): Promise<CeremonyAck>;
  handOver(args: { tenderId: TenderId; newDirectory: ArrayBuffer; newCode: string }): Promise<CeremonyAck>;
  requestEarlyShred(args: { tenderId: TenderId; firstShare: string; secondShare: string }): Promise<CeremonyAck>;
  reanchor(args: { tenderId: TenderId; firstShare: string; secondShare: string }): Promise<CeremonyAck>;
  directoryView(): Promise<DirectoryView>;
  addDirectoryDevice(args: {
    publicKeys: string;
    /** The key whose holder gets another PC, or null for someone new, whose key the core makes. */
    keyId: string | null;
    person: string | null;
    role: string;
    fingerprintCode: CodeSymbols;
  }): Promise<DirectoryView>;
  markDirectoryInactive(args: { deviceId: string }): Promise<DirectoryView>;
  signDirectory(): Promise<SignedDirectory>;
  deliverKeys(args: { tenderId: TenderId }): Promise<boolean>;
  wipeHeritageIndex(): Promise<boolean>;
  pinnedAuthorityCode(): Promise<string>;
  keyRingView(): Promise<KeyRing>;
  revokeKey(args: { keyId: string }): Promise<KeyChange>;
  reassignKey(args: { keyId: string; successor: string }): Promise<KeyChange>;
  renameKey(args: { keyId: string; person: string }): Promise<KeyRing>;
  /** `told` is the number of unsent changes that the person was shown, or null when nobody could count them. */
  destroyLocalData(args: { confirm: string; told: number | null }): Promise<boolean>;
  installLicenceFile(): Promise<Licence | null>;
  licence(): Promise<Licence>;
  checkForUpdate(): Promise<UpdateOffer>;
  installUpdate(args: { version: string }): Promise<UpdateOffer>;
  diagnosticLog(): Promise<z.infer<typeof DiagnosticLog>>;
  replaceAuthorityPc(args: {
    oldDirectory: ArrayBuffer;
    oldCode: string;
    firstShare: string;
    secondShare: string;
  }): Promise<SignedDirectory>;
  smsEnabled(): Promise<SmsEnabled>;
  setSmsEnabled(args: { enabled: boolean }): Promise<SmsEnabled>;
  standbyPc(): Promise<StandbyPc>;
  setStandbyPc(args: { deviceId: string | null }): Promise<StandbyPc>;
  notificationRoutes(): Promise<NotificationRoutes>;
  saveNotificationRoutes(args: {
    smtpHost: string | null;
    smtpPort: number | null;
    smtpUser: string | null;
    smtpPass: string | null;
    smtpFrom: string | null;
    ntfyUrl: string | null;
    ntfyToken: string | null;
    smsUrl: string | null;
    smsUser: string | null;
    smsPass: string | null;
    modemPort: string | null;
    smsOrder: SmsRouteKind[] | null;
  }): Promise<NotificationRoutes>;
  testNotificationRoute(args: { channel: string }): Promise<boolean>;
  checkSmsHealth(): Promise<SmsHealth>;
  withAuthorityVisible(): Promise<AuthorityStatus>;
  setWithAuthorityVisible(args: { visible: boolean }): Promise<AuthorityStatus>;
  organisationNames(): Promise<OrganisationNames>;
  setOrganisationNames(args: { names: string[]; clients: string[] }): Promise<OrganisationNames>;
  draftWinThemes(args: { tenderId: TenderId }): Promise<WinDraft>;
  layoutCheck(args: { tenderId: TenderId }): Promise<LayoutCheck>;
  installedLibrary(): Promise<InstalledLibrary>;
  installLibraryFile(): Promise<InstalledLibrary | null>;
  checkLibraryUpdate(): Promise<InstalledLibrary>;
  searchMailArchive(args: { query: string }): Promise<MailHit[] | null>;
  submissionQuality(args: { tenderId: TenderId }): Promise<QualityLearning>;
  winningHistory(args: { tenderId: TenderId }): Promise<WinningHistory>;
  /** The same title again replaces the entry. */
  addPastTender(args: PastTender): Promise<null>;
  provenSet(): Promise<ProvenSet>;
  saveProvenSetItem(args: { fileName: string; note: string }): Promise<ProvenSet>;
  handOverProvenSet(): Promise<ProvenSet>;
  /** The Proven Sets that others in the team handed over, the newest first. */
  provenSetArchive(): Promise<HandedOver[]>;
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

/** The app has locked, and the lock screen takes over, or the disk refused what the core wanted to write. */
export const isDenied = (error: unknown) => error instanceof CoreRefusal && error.code === "denied";

/** The hosted Work Pack refuses this PC, because the two clocks are too far apart (ADR-0098). */
export const isClockOff = (error: unknown) => error instanceof CoreRefusal && error.code === "clock_off";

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
    myInAppAlerts: (args) => call(transport, InAppAlertList, "my_in_app_alerts", args),
    openSource: (args) => call(transport, SourcePage, "open_source", args),
    renderSourceCrop: (args) => call(transport, SourceCrop, "render_source_crop", args),
    thisPc: () => call(transport, ThisPc, "this_pc"),
    firstRecoveryKit: () => call(transport, RecoveryKit, "first_recovery_kit"),
    startOrganisation: async (args) => {
      await transport("start_organisation", args);
    },
    workPackPlace: () => call(transport, WorkPackPlace, "work_pack_place"),
    chooseWorkPackFolder: () => call(transport, WorkPackPlace.nullable(), "choose_work_pack_folder"),
    pinAuthority: async ({ directory, fingerprintCode }) => {
      await transport("pin_authority", { directory: Array.from(new Uint8Array(directory)), fingerprintCode });
    },
    confirmRepin: async ({ directory, fingerprintCode }) => {
      await transport("confirm_repin", { directory: Array.from(new Uint8Array(directory)), fingerprintCode });
    },
    readinessDetail: (args) => call(transport, ReadinessDetail, "readiness_detail", args),
    finalPolish: (args) => call(transport, FinalPolish, "final_polish", args),
    decideSuggestion: (args) => call(transport, FinalPolish, "decide_suggestion", args),
    changeTrace: (args) => call(transport, ChangeTrace, "change_trace", args),
    draftSuggestion: (args) => call(transport, SuggestionDraft, "draft_suggestion", args),
    takeBackSuggestion: (args) => call(transport, FinalPolish, "take_back_suggestion", args),
    releaseBid: (args) => call(transport, FinalPolish, "release_bid", args),
    reviewRelease: (args) => call(transport, SectionWorkspace, "review_release", args),
    saveBidPack: (args) => call(transport, BidPackSaved.nullable(), "save_bid_pack", args),
    alertsDelivery: (args) => call(transport, AlertsDelivery, "alerts_delivery", args),
    notificationSettings: () => call(transport, NotificationSettings, "notification_settings"),
    saveNotificationSettings: (args) => call(transport, NotificationSettings, "save_notification_settings", args),
    pilotMetrics: (args) => call(transport, PilotMetrics, "pilot_metrics", args),
    heritageSearch: (args) => call(transport, HeritageSearch, "heritage_search", args),
    offeredPassages: (args) => call(transport, OfferedPassages, "offered_passages", args),
    offerPassage: (args) => call(transport, OfferedPassages, "offer_passage", args),
    withdrawOffer: (args) => call(transport, OfferedPassages, "withdraw_offer", args),
    updateRequirementStatus: (args) => call(transport, SectionWorkspace, "update_requirement_status", args),
    attachEvidence: (args) => call(transport, SectionWorkspace, "attach_evidence", args),
    requestMissingItem: (args) => call(transport, MissingItem, "request_missing_item", args),
    waiveMissingItem: (args) => call(transport, MissingItem, "waive_missing_item", args),
    moveRequirement: (args) => call(transport, AuthorityDesk, "move_requirement", args),
    setMilestone: (args) => call(transport, ReadinessDetail, "set_milestone", args),
    logMissingItem: (args) => call(transport, SectionWorkspace, "log_missing_item", args),
    setSectionPublishable: (args) => call(transport, SectionWorkspace, "set_section_publishable", args),
    operationsOverview: (args) => call(transport, OperationsOverview, "operations_overview", args),
    confirmOrChangeDeadline: (args) => call(transport, OperationsOverview, "confirm_or_change_deadline", args),
    interrogateTender: (args) => call(transport, InterrogationAnswer, "interrogate_tender", args),
    exportCalendarIcs: (args) => call(transport, CalendarIcs, "export_calendar_ics", args),
    exportAuditLog: () => call(transport, AuditLogJson, "export_audit_log"),
    heritageFolders: () => call(transport, HeritageFolders, "heritage_folders"),
    saveHeritageFolder: (args) => call(transport, z.array(HeritageScope).nullable(), "save_heritage_folder", args),
    removeHeritageFolder: (args) => call(transport, z.array(HeritageScope), "remove_heritage_folder", args),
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
        lostBecause: args.lostBecause ?? null,
      }),
    toggleCriticalFlag: (args) => call(transport, OperationsOverview, "toggle_critical_flag", args),
    appLockAction: (args) => call(transport, AppLockStatus, "app_lock_action", args),
    chooseTenderFiles: () => call(transport, z.array(ChosenFile), "choose_tender_files"),
    ingestTenderFile: (args) => call(transport, IngestResult, "ingest_tender_file", args),
    setBidRules: (args) => call(transport, AuthorityDesk, "set_bid_rules", args),
    ruleOnGate: (args) => call(transport, AuthorityDesk, "rule_on_gate", args),
    ruleOnCounting: (args) => call(transport, AuthorityDesk, "rule_on_counting", args),
    raiseDoubt: (args) => call(transport, AuthorityDesk, "raise_doubt", args),
    settleDoubt: (args) => call(transport, AuthorityDesk, "settle_doubt", args),
    overrideRequirement: (args) => call(transport, OperationsOverview, "override_requirement", args),
    allowReuse: (args) => call(transport, Reuse, "allow_reuse", args),
    rateHeritageMatch: (args) => call(transport, MatchRatingAck, "rate_heritage_match", args),
    saveBlindPack: (args) => call(transport, BidPackSaved.nullable(), "save_blind_pack", args),
    readBlindSheet: (args) => call(transport, BlindSheet.nullable(), "read_blind_sheet", args),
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
    sectionOwners: (args) => call(transport, SectionOwners, "section_owners", args),
    setSectionOwners: (args) => call(transport, SectionOwners, "set_section_owners", args),
    joinWorkpack: (args) => call(transport, WorkpackSummary, "join_workpack", args),
    recoverKeys: (args) =>
      call(transport, Recovered, "recover_keys", {
        tenderId: args.tenderId,
        oldDirectory: Array.from(new Uint8Array(args.oldDirectory)),
        oldCode: args.oldCode,
        firstShare: args.firstShare,
        secondShare: args.secondShare,
      }),
    nextRecoveryKit: (args) => call(transport, RecoveryKit, "next_recovery_kit", args),
    changeRecoveryKit: (args) => call(transport, KitInForce, "change_recovery_kit", args),
    rewriteRecoveryGrants: () => call(transport, KitInForce, "rewrite_recovery_grants"),
    takeOverProposal: (args) => call(transport, TakeOverProposal, "take_over_proposal", args),
    takeOver: (args) => call(transport, CeremonyAck, "take_over", args),
    rotateKey: (args) => call(transport, CeremonyAck, "rotate_key", args),
    handOver: (args) =>
      call(transport, CeremonyAck, "hand_over", {
        tenderId: args.tenderId,
        newDirectory: Array.from(new Uint8Array(args.newDirectory)),
        newCode: args.newCode,
      }),
    requestEarlyShred: (args) => call(transport, CeremonyAck, "request_early_shred", args),
    reanchor: (args) => call(transport, CeremonyAck, "reanchor", args),
    directoryView: () => call(transport, DirectoryView, "directory_view"),
    addDirectoryDevice: (args) => call(transport, DirectoryView, "add_directory_device", args),
    markDirectoryInactive: (args) => call(transport, DirectoryView, "mark_directory_inactive", args),
    signDirectory: () => call(transport, SignedDirectory, "sign_directory"),
    deliverKeys: (args) => call(transport, z.boolean(), "deliver_keys", args),
    wipeHeritageIndex: () => call(transport, z.boolean(), "wipe_heritage_index"),
    pinnedAuthorityCode: () => call(transport, FingerprintCode, "pinned_authority_code"),
    keyRingView: () => call(transport, KeyRing, "key_ring_view"),
    revokeKey: (args) => call(transport, KeyChange, "revoke_key", args),
    reassignKey: (args) => call(transport, KeyChange, "reassign_key", args),
    renameKey: (args) => call(transport, KeyRing, "rename_key", args),
    destroyLocalData: (args) => call(transport, z.boolean(), "destroy_local_data", args),
    installLicenceFile: () => call(transport, Licence.nullable(), "install_licence_file"),
    licence: () => call(transport, Licence, "licence"),
    checkForUpdate: () => call(transport, UpdateOffer, "check_for_update"),
    installUpdate: (args) => call(transport, UpdateOffer, "install_update", args),
    diagnosticLog: () => call(transport, DiagnosticLog, "diagnostic_log"),
    replaceAuthorityPc: (args) =>
      call(transport, SignedDirectory, "replace_authority_pc", {
        oldDirectory: Array.from(new Uint8Array(args.oldDirectory)),
        oldCode: args.oldCode,
        firstShare: args.firstShare,
        secondShare: args.secondShare,
      }),
    smsEnabled: () => call(transport, SmsEnabled, "sms_enabled"),
    setSmsEnabled: (args) => call(transport, SmsEnabled, "set_sms_enabled", args),
    standbyPc: () => call(transport, StandbyPc, "standby_pc"),
    setStandbyPc: (args) => call(transport, StandbyPc, "set_standby_pc", args),
    notificationRoutes: () => call(transport, NotificationRoutes, "notification_routes"),
    saveNotificationRoutes: (args) => call(transport, NotificationRoutes, "save_notification_routes", { routes: args }),
    testNotificationRoute: (args) => call(transport, z.boolean(), "test_notification_route", args),
    checkSmsHealth: () => call(transport, SmsHealth, "check_sms_health"),
    withAuthorityVisible: () => call(transport, AuthorityStatus, "with_authority_visible"),
    setWithAuthorityVisible: (args) => call(transport, AuthorityStatus, "set_with_authority_visible", args),
    organisationNames: () => call(transport, OrganisationNames, "organisation_names"),
    setOrganisationNames: (args) => call(transport, OrganisationNames, "set_organisation_names", args),
    draftWinThemes: (args) => call(transport, WinDraft, "draft_win_themes", args),
    layoutCheck: (args) => call(transport, LayoutCheck, "layout_check", args),
    installedLibrary: () => call(transport, InstalledLibrary, "installed_library"),
    installLibraryFile: () => call(transport, InstalledLibrary.nullable(), "install_library_file"),
    checkLibraryUpdate: () => call(transport, InstalledLibrary, "check_library_update"),
    searchMailArchive: (args) => call(transport, z.array(MailHit).nullable(), "search_mail_archive", args),
    submissionQuality: (args) => call(transport, QualityLearning, "submission_quality", args),
    winningHistory: (args) => call(transport, WinningHistory, "winning_history", args),
    addPastTender: (args) => call(transport, z.null(), "add_past_tender", { ...args }),
    provenSet: () => call(transport, ProvenSet, "proven_set"),
    saveProvenSetItem: (args) => call(transport, ProvenSet, "save_proven_set_item", args),
    handOverProvenSet: () => call(transport, ProvenSet, "hand_over_proven_set"),
    provenSetArchive: () => call(transport, z.array(HandedOver), "proven_set_archive"),
  };
}
