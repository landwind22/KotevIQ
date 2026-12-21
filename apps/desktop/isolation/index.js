// A plain script, because ES modules do not load in the isolation frame.
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const HASH = /^[0-9a-f]{64}$/;
const CODE_SYMBOLS = /^[0-9A-Za-z]{32}$/;
const PLAIN_DATE = /^\d{4}-\d{2}-\d{2}$/;
const REQ_STATUS = new Set(["extracted", "assigned", "in_progress", "met", "partly_met", "not_met", "not_found"]);
const EVIDENCE_FORM = new Set(["extract", "whole_file"]);
const MAX_DIRECTORY_BYTES = 64 * 1024;
const MAX_DRAFT_BASE64_LENGTH = 5_600_000;
const MAX_TEXT_LENGTH = 200;
const BASE64_PATTERN = /^[A-Za-z0-9+/]+={0,2}$/;
const MAX_MEDIUM_TEXT_LENGTH = 512;
const isId = (value) => typeof value === "string" && UUID.test(value);
const isSha256Hex = (value) => typeof value === "string" && HASH.test(value);
const isPage = (value) => Number.isInteger(value) && value >= 1;
const isBool = (value) => typeof value === "boolean";
const isCode = (value) => typeof value === "string" && CODE_SYMBOLS.test(value);
const isByte = (value) => Number.isInteger(value) && value >= 0 && value <= 255;
const isDirectory = (value) => Array.isArray(value) && value.length <= MAX_DIRECTORY_BYTES && value.every(isByte);
const OUTCOME = new Set(["won", "lost", "withdrawn", "no_bid"]);
const LOCK_ACTION = new Set(["status", "lock", "unlock", "configure"]);
const EXPORT_FORMAT = new Set(["csv", "json"]);
const DATASET_KIND = new Set(["synthetic", "pilot"]);
const ONLINE_DRAFT_REASON = new Set(["insufficient_local", "outdated_local", "flawed_local"]);
const isShortText = (value) => typeof value === "string" && value.length <= MAX_TEXT_LENGTH && !/[\p{Cc}]/u.test(value);
const isOptShortText = (value) => value === null || isShortText(value);
const isOptMediumText = (value) =>
  value === null || (typeof value === "string" && value.length <= MAX_MEDIUM_TEXT_LENGTH && !/[\p{Cc}]/u.test(value));
const isOptApiKey = (value) =>
  value === null ||
  (typeof value === "string" && value.length <= MAX_MEDIUM_TEXT_LENGTH && /^[\x21-\x7e]*$/.test(value));
const isNonEmptyShortText = (value) => isShortText(value) && value.trim().length > 0;
const isLongText = (value) => typeof value === "string" && value.length <= 250_000;
const isOptLongText = (value) => value === null || isLongText(value);
const isOnlineDraftReason = (value) => typeof value === "string" && ONLINE_DRAFT_REASON.has(value);
const isPathText = (value) =>
  typeof value === "string" && value.trim().length > 0 && value.length <= 4096 && !/[\p{Cc}]/u.test(value);
const isOptPasscode = (value) =>
  value === null || (typeof value === "string" && value.length <= 128 && !/[\p{Cc}]/u.test(value));
const isOptUint = (value) => value === null || (Number.isInteger(value) && value >= 0 && value <= 100_000);
const isUint = (value) => Number.isInteger(value) && value >= 0 && value <= 100_000;
const isMillis = (value) => Number.isSafeInteger(value);
const isOptId = (value) => value === null || isId(value);
const isOutcome = (value) => typeof value === "string" && OUTCOME.has(value);
const isLockAction = (value) => typeof value === "string" && LOCK_ACTION.has(value);
const isExportFormat = (value) => typeof value === "string" && EXPORT_FORMAT.has(value);
const isDatasetKind = (value) => typeof value === "string" && DATASET_KIND.has(value);
const isReqStatus = (value) => typeof value === "string" && REQ_STATUS.has(value);
const isEvidenceForm = (value) => typeof value === "string" && EVIDENCE_FORM.has(value);
const isDate = (value) => typeof value === "string" && PLAIN_DATE.test(value);
const isOptDate = (value) => value === null || isDate(value);
const isBase64Draft = (value) =>
  typeof value === "string" &&
  value.length > 0 &&
  value.length <= MAX_DRAFT_BASE64_LENGTH &&
  value.length % 4 === 0 &&
  BASE64_PATTERN.test(value);

const ARGUMENTS = {
  session: {},
  sync_status: {},
  authority_desk: { tenderId: isSha256Hex },
  my_section: { tenderId: isSha256Hex },
  open_source: { docId: isId, page: isPage },
  this_pc: {},
  pin_authority: { directory: isDirectory, fingerprintCode: isCode },
  readiness_detail: { tenderId: isSha256Hex },
  final_polish: { tenderId: isSha256Hex },
  decide_suggestion: { tenderId: isSha256Hex, suggestionId: isId, accepted: isBool },
  release_bid: { tenderId: isSha256Hex },
  alerts_delivery: { tenderId: isSha256Hex },
  pilot_metrics: { tenderId: isSha256Hex },
  heritage_search: { tenderId: isSha256Hex, query: isShortText },
  update_requirement_status: { tenderId: isSha256Hex, reqId: isId, status: isReqStatus },
  attach_evidence: {
    tenderId: isSha256Hex,
    reqId: isId,
    contentHash: isSha256Hex,
    form: isEvidenceForm,
    docDate: isOptDate,
    expiresOn: isOptDate,
  },
  log_missing_item: { tenderId: isSha256Hex, reqId: isId, brief: isNonEmptyShortText, dueDate: isOptDate },
  set_section_publishable: { tenderId: isSha256Hex, publishable: isBool },
  operations_overview: { tenderId: isSha256Hex },
  confirm_or_change_deadline: {
    tenderId: isSha256Hex,
    deadlineMs: isMillis,
    tz: isNonEmptyShortText,
    submissionMethod: isNonEmptyShortText,
  },
  interrogate_tender: { tenderId: isSha256Hex, question: isNonEmptyShortText },
  export_calendar_ics: { tenderId: isSha256Hex },
  export_audit_log: {},
  save_heritage_folder: { folderPath: isPathText, allow: isBool },
  run_heritage_index: {},
  record_outcome: {
    tenderId: isSha256Hex,
    outcome: isOutcome,
    debrief: isShortText,
    baselineHours: isUint,
    actualHours: isUint,
    contractValueBand: isOptShortText,
    currency: isOptShortText,
    lossReasonCode: isOptShortText,
  },
  toggle_critical_flag: { tenderId: isSha256Hex, critical: isBool },
  app_lock_action: { action: isLockAction, passcode: isOptPasscode, timeoutMinutes: isOptUint },
  ingest_document_text: { tenderId: isSha256Hex, fileName: isNonEmptyShortText, amends: isOptId, text: isLongText },
  override_requirement: { tenderId: isSha256Hex, reqId: isId, status: isReqStatus, reason: isNonEmptyShortText },
  rate_heritage_match: { tenderId: isSha256Hex, contentHash: isSha256Hex, useful: isBool, forgotten: isBool },
  import_evaluator_scorecards: { format: isExportFormat, payload: isLongText },
  import_eval_report: {
    tenderId: isSha256Hex,
    payload: isLongText,
    datasetKind: isDatasetKind,
    mode: isNonEmptyShortText,
    measuredOn: isDate,
    medianToksHundredths: isOptUint,
    peakRssMib: isOptUint,
  },
  export_analytics_bundle: { tenderId: isSha256Hex, format: isExportFormat },
  mode_b_status: {},
  configure_mode_b: {
    modeALock: isBool,
    providerName: isOptShortText,
    baseUrl: isOptMediumText,
    model: isOptShortText,
    apiKey: isOptApiKey,
    contractVerified: isBool,
  },
  preview_online_draft: {
    tenderId: isSha256Hex,
    reqId: isId,
    reason: isOnlineDraftReason,
    priorDraft: isOptLongText,
    guidance: isOptMediumText,
  },
  generate_online_draft: {
    tenderId: isSha256Hex,
    reqId: isId,
    reason: isOnlineDraftReason,
    redactedExcerpt: isLongText,
    expectedExcerptHash: isSha256Hex,
    redactions: isUint,
    previewConfirmed: isBool,
    saveAsSuggestion: isBool,
  },
  list_workpacks: {},
  sync_workpack: {},
  publish_section_version: {
    tenderId: isSha256Hex,
    contentBase64: isBase64Draft,
  },
  download_section_version: {
    tenderId: isSha256Hex,
    versionId: isSha256Hex,
  },
  create_workpack: {
    title: isNonEmptyShortText,
    buyer: isOptShortText,
    referenceNo: isOptShortText,
    jurisdiction: isOptShortText,
  },
  join_workpack: {
    tenderId: isSha256Hex,
  },
};

function allowed(message) {
  if (typeof message?.cmd !== "string") return false;
  if (!Object.hasOwn(ARGUMENTS, message.cmd)) return message.cmd.startsWith("plugin:");
  const expected = ARGUMENTS[message.cmd];
  const args = message.payload ?? {};
  if (typeof args !== "object" || Array.isArray(args)) return false;
  const names = Object.keys(args);
  return (
    names.length === Object.keys(expected).length &&
    names.every((name) => Object.hasOwn(expected, name) && expected[name](args[name]))
  );
}

window.__TAURI_ISOLATION_HOOK__ = (message) =>
  allowed(message) ? message : { ...message, cmd: "refused_by_isolation" };
