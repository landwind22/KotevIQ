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
const isScopeId = (value) => isId(value) || (typeof value === "string" && /^scope-[0-9a-z]{1,16}$/.test(value));
const isSha256Hex = (value) => typeof value === "string" && HASH.test(value);
const isPage = (value) => Number.isInteger(value) && value >= 1;
const isBbox = (value) =>
  Array.isArray(value) &&
  value.length === 4 &&
  value.every((n) => Number.isInteger(n) && n >= 0 && n <= 10_000) &&
  value[0] < value[2] &&
  value[1] < value[3];
const isOptCropWidth = (value) => value === null || (Number.isInteger(value) && value >= 64 && value <= 1_600);
const isBool = (value) => typeof value === "boolean";
const isCode = (value) => typeof value === "string" && CODE_SYMBOLS.test(value);
const isShare = (value) =>
  typeof value === "string" && value.length >= 8 && value.length <= 256 && !/[\p{Cc}]/u.test(value);
const isDeviceList = (value) => Array.isArray(value) && value.length <= 64 && value.every(isId);
const isByte = (value) => Number.isInteger(value) && value >= 0 && value <= 255;
const isDirectory = (value) => Array.isArray(value) && value.length <= MAX_DIRECTORY_BYTES && value.every(isByte);
const OUTCOME = new Set(["won", "lost", "withdrawn", "no_bid"]);
const LOSS_REASON = new Set([
  "price",
  "technical_score",
  "not_conforming",
  "track_record",
  "local_content",
  "delivery_time",
  "capacity",
  "buyer_stopped",
  "other",
]);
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
/** The core says how many names it takes, in words the Authority can act on. This only bounds what is sent. */
const isNameLine = (value) => typeof value === "string" && value.length <= 2_000 && !/[\p{Cc}]/u.test(value);
const isNameList = (value) => Array.isArray(value) && value.length <= 200 && value.every(isNameLine);
const isLongText = (value) => typeof value === "string" && value.length <= 250_000;
const isOptLongText = (value) => value === null || isLongText(value);
const isOnlineDraftReason = (value) => typeof value === "string" && ONLINE_DRAFT_REASON.has(value);
const isOptPasscode = (value) =>
  value === null || (typeof value === "string" && value.length <= 128 && !/[\p{Cc}]/u.test(value));
const isOptUint = (value) => value === null || (Number.isInteger(value) && value >= 0 && value <= 100_000);
const isUint = (value) => Number.isInteger(value) && value >= 0 && value <= 100_000;
/** A count that the core gave this window, and that it sends back. The core holds it in 32 bits. */
const isOptCount = (value) => value === null || (Number.isInteger(value) && value >= 0 && value <= 0xffff_ffff);
const isFileNo = (value) => Number.isInteger(value) && value >= 1 && value <= 0xffff_ffff;
const isMillis = (value) => Number.isSafeInteger(value);
const isOptMillis = (value) => value === null || isMillis(value);
const DOUBT_KIND = new Set(["not_in_source", "wrong_words", "wrong_meaning", "weak_source"]);
const DOUBT_OUTCOME = new Set(["stands", "corrected", "struck"]);
const isDoubtKind = (value) => typeof value === "string" && DOUBT_KIND.has(value);
const isDoubtOutcome = (value) => typeof value === "string" && DOUBT_OUTCOME.has(value);
/** The words of a clause, which can be longer than a reason. */
const isOptQuote = (value) =>
  value === null || (typeof value === "string" && value.length <= 4_000 && !/[\p{Cc}]/u.test(value));
const BINDING = new Set(["gate", "required", "optional"]);
const isOptBinding = (value) => value === null || (typeof value === "string" && BINDING.has(value));
const IMPORTANCE = new Set(["normal", "important", "critical"]);
/** How a requirement counts, and no field but the three that the core reads. */
const isCounting = (value) =>
  typeof value === "object" &&
  value !== null &&
  Object.keys(value).length === 3 &&
  typeof value.importance === "string" &&
  IMPORTANCE.has(value.importance) &&
  isBool(value.needs_document) &&
  isBool(value.applies);
const isOptId = (value) => value === null || isId(value);
const isOptSha256Hex = (value) => value === null || isSha256Hex(value);
const DEPARTMENT = new Set(["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"]);
/** One owner for each section at most, and no field but the two the core reads. */
const isOwner = (value) =>
  typeof value === "object" &&
  value !== null &&
  Object.keys(value).length === 2 &&
  DEPARTMENT.has(value.department) &&
  isId(value.keyId);
const isOwners = (value) => Array.isArray(value) && value.length <= DEPARTMENT.size && value.every(isOwner);
const isOutcome = (value) => typeof value === "string" && OUTCOME.has(value);
const isOptLossReason = (value) => value === null || (typeof value === "string" && LOSS_REASON.has(value));
const isLockAction = (value) => typeof value === "string" && LOCK_ACTION.has(value);
const isEvaluator = (value) => value === 1 || value === 2;
const isGap = (value) => Number.isInteger(value) && value >= 1 && value <= 10_000;
const isPackLanguage = (value) => value === "en" || value === "fr";
const isExportFormat = (value) => typeof value === "string" && EXPORT_FORMAT.has(value);
const isDatasetKind = (value) => typeof value === "string" && DATASET_KIND.has(value);
const isReleaseRule = (value) => value === "overall" || value === "others";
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
  my_section: { tenderId: isSha256Hex, sectionId: isOptId },
  my_in_app_alerts: { tenderId: isSha256Hex },
  open_source: { docId: isId, page: isPage },
  render_source_crop: { docId: isId, page: isPage, bbox: isBbox, maxWidth: isOptCropWidth },
  this_pc: {},
  pin_authority: { directory: isDirectory, fingerprintCode: isCode },
  first_recovery_kit: {},
  start_organisation: { person: isNonEmptyShortText, firstShare: isShare, secondShare: isShare },
  work_pack_place: {},
  choose_work_pack_folder: {},
  readiness_detail: { tenderId: isSha256Hex },
  final_polish: { tenderId: isSha256Hex },
  decide_suggestion: { tenderId: isSha256Hex, suggestionId: isId, accepted: isBool, reason: isShortText },
  change_trace: { tenderId: isSha256Hex },
  draft_suggestion: { tenderId: isSha256Hex, reqId: isId },
  take_back_suggestion: { tenderId: isSha256Hex, suggestionId: isId },
  release_bid: { tenderId: isSha256Hex },
  review_release: { tenderId: isSha256Hex, sectionId: isId, approvalId: isId, accepted: isBool },
  save_bid_pack: { tenderId: isSha256Hex },
  alerts_delivery: { tenderId: isSha256Hex },
  notification_settings: {},
  save_notification_settings: {
    email: isOptShortText,
    pushEndpoint: isOptMediumText,
    smsNumber: isOptShortText,
    timeZone: isNonEmptyShortText,
    bidManager: isBool,
  },
  pilot_metrics: { tenderId: isSha256Hex },
  heritage_folders: {},
  heritage_search: { tenderId: isSha256Hex, query: isShortText },
  offered_passages: { tenderId: isSha256Hex },
  offer_passage: {
    tenderId: isSha256Hex,
    reqId: isId,
    contentHash: isSha256Hex,
    passageHash: isSha256Hex,
    note: isOptShortText,
  },
  withdraw_offer: { tenderId: isSha256Hex, offerId: isId },
  update_requirement_status: { tenderId: isSha256Hex, reqId: isId, status: isReqStatus },
  attach_evidence: {
    tenderId: isSha256Hex,
    reqId: isId,
    contentHash: isSha256Hex,
    form: isEvidenceForm,
    docDate: isOptDate,
    expiresOn: isOptDate,
  },
  request_missing_item: { tenderId: isSha256Hex, itemId: isId },
  waive_missing_item: { tenderId: isSha256Hex, itemId: isId, reason: isNonEmptyShortText },
  move_requirement: { tenderId: isSha256Hex, reqId: isId, toSectionId: isId },
  set_milestone: { tenderId: isSha256Hex, milestoneId: isOptId, name: isNonEmptyShortText, dueMs: isMillis },
  log_missing_item: { tenderId: isSha256Hex, reqId: isId, brief: isNonEmptyShortText },
  set_section_publishable: { tenderId: isSha256Hex, sectionId: isId, publishable: isBool },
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
  save_heritage_folder: { allow: isBool },
  remove_heritage_folder: { scopeId: isScopeId },
  run_heritage_index: {},
  record_outcome: {
    tenderId: isSha256Hex,
    outcome: isOutcome,
    debrief: isShortText,
    baselineHours: isUint,
    actualHours: isUint,
    contractValueBand: isOptShortText,
    currency: isOptShortText,
    lostBecause: isOptLossReason,
  },
  toggle_critical_flag: { tenderId: isSha256Hex, critical: isBool },
  app_lock_action: { action: isLockAction, passcode: isOptPasscode, timeoutMinutes: isOptUint },
  choose_tender_files: {},
  ingest_tender_file: { tenderId: isSha256Hex, fileNo: isFileNo, amends: isOptId },
  with_authority_visible: {},
  set_with_authority_visible: { visible: isBool },
  organisation_names: {},
  set_organisation_names: { names: isNameList, clients: isNameList },
  draft_win_themes: { tenderId: isSha256Hex },
  layout_check: { tenderId: isSha256Hex },
  installed_library: {},
  install_library_file: {},
  check_library_update: {},
  search_mail_archive: { query: isNonEmptyShortText },
  submission_quality: { tenderId: isSha256Hex },
  winning_history: { tenderId: isSha256Hex },
  add_past_tender: {
    corrects: isOptSha256Hex,
    title: isNonEmptyShortText,
    outcome: isOutcome,
    buyer: isOptShortText,
    contractValueBand: isOptShortText,
    lostBecause: isOptLossReason,
    debrief: isShortText,
  },
  proven_set: {},
  save_proven_set_item: { fileName: isNonEmptyShortText, note: isShortText },
  hand_over_proven_set: {},
  proven_set_archive: {},
  set_bid_rules: { tenderId: isSha256Hex, rule: isReleaseRule, leastBp: isUint, components: isNameList },
  rule_on_gate: { tenderId: isSha256Hex, reqId: isId, isGate: isBool, reason: isNonEmptyShortText },
  rule_on_counting: { tenderId: isSha256Hex, reqId: isId, counting: isCounting, reason: isNonEmptyShortText },
  raise_doubt: {
    tenderId: isSha256Hex,
    reqId: isId,
    acceptedAt: isOptMillis,
    kind: isDoubtKind,
    note: isNonEmptyShortText,
  },
  settle_doubt: {
    tenderId: isSha256Hex,
    doubtId: isId,
    outcome: isDoubtOutcome,
    quote: isOptQuote,
    binding: isOptBinding,
    reason: isNonEmptyShortText,
  },
  override_requirement: { tenderId: isSha256Hex, reqId: isId, status: isReqStatus, reason: isNonEmptyShortText },
  allow_reuse: { contentHash: isSha256Hex, flags: isNameList, clients: isNameList, isAllowed: isBool },
  rate_heritage_match: {
    tenderId: isSha256Hex,
    sectionId: isId,
    contentHash: isSha256Hex,
    useful: isBool,
    forgotten: isBool,
  },
  save_blind_pack: {
    tenderId: isSha256Hex,
    evaluator: isEvaluator,
    agreedGapBp: isGap,
    language: isPackLanguage,
  },
  read_blind_sheet: { tenderId: isSha256Hex },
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
    sectionId: isId,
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
    owners: isOwners,
  },
  section_owners: { tenderId: isOptSha256Hex },
  set_section_owners: { tenderId: isSha256Hex, owners: isOwners },
  join_workpack: {
    tenderId: isSha256Hex,
  },
  recover_keys: {
    tenderId: isSha256Hex,
    oldDirectory: isDirectory,
    oldCode: isShare,
    firstShare: isShare,
    secondShare: isShare,
  },
  next_recovery_kit: {
    firstShare: isShare,
    secondShare: isShare,
  },
  change_recovery_kit: {
    firstShare: isShare,
    secondShare: isShare,
  },
  rewrite_recovery_grants: {},
  take_over_proposal: {
    tenderId: isSha256Hex,
    lost: isId,
    lostAt: isMillis,
    successor: isId,
  },
  take_over: {
    tenderId: isSha256Hex,
    keepCode: isShare,
    removed: isDeviceList,
    firstShare: isShare,
    secondShare: isShare,
  },
  rotate_key: {
    tenderId: isSha256Hex,
    removed: isDeviceList,
  },
  hand_over: {
    tenderId: isSha256Hex,
    newDirectory: isDirectory,
    newCode: isShare,
  },
  request_early_shred: {
    tenderId: isSha256Hex,
    firstShare: isShare,
    secondShare: isShare,
  },
  reanchor: {
    tenderId: isSha256Hex,
    firstShare: isShare,
    secondShare: isShare,
  },
  directory_view: {},
  add_directory_device: {
    publicKeys: isLongText,
    keyId: isOptId,
    person: isOptShortText,
    role: isShortText,
    fingerprintCode: isCode,
  },
  mark_directory_inactive: { deviceId: isId },
  sign_directory: {},
  deliver_keys: { tenderId: isSha256Hex },
  confirm_repin: { directory: isDirectory, fingerprintCode: isCode },
  wipe_heritage_index: {},
  pinned_authority_code: {},
  key_ring_view: {},
  revoke_key: { keyId: isId },
  reassign_key: { keyId: isId, successor: isNonEmptyShortText },
  rename_key: { keyId: isId, person: isNonEmptyShortText },
  destroy_local_data: { confirm: isShortText, told: isOptCount },
  install_licence_file: {},
  licence: {},
  diagnostic_log: {},
  check_for_update: {},
  install_update: { version: isNonEmptyShortText },
  replace_authority_pc: {
    oldDirectory: isDirectory,
    oldCode: isShare,
    firstShare: isShare,
    secondShare: isShare,
  },
  sms_enabled: {},
  set_sms_enabled: { enabled: isBool },
  standby_pc: {},
  set_standby_pc: { deviceId: (value) => value === null || isId(value) },
  notification_routes: {},
  save_notification_routes: {
    routes: (value) => {
      if (value === null || typeof value !== "object" || Array.isArray(value)) return false;
      const expected = {
        smtpHost: isOptShortText,
        smtpPort: (port) => port === null || (Number.isInteger(port) && port >= 1 && port <= 65535),
        smtpUser: isOptShortText,
        smtpPass: isOptMediumText,
        smtpFrom: isOptShortText,
        ntfyUrl: isOptMediumText,
        ntfyToken: isOptMediumText,
        smsUrl: isOptMediumText,
        smsUser: isOptShortText,
        smsPass: isOptMediumText,
        modemPort: isOptMediumText,
        smsOrder: (order) =>
          order === null ||
          (Array.isArray(order) &&
            order.length === 3 &&
            new Set(order).size === 3 &&
            order.every((item) => item === "sms_android" || item === "sms_modem" || item === "sms_aggregator")),
      };
      const names = Object.keys(value);
      return (
        names.length === Object.keys(expected).length &&
        names.every((name) => Object.hasOwn(expected, name) && expected[name](value[name]))
      );
    },
  },
  test_notification_route: { channel: isShortText },
  check_sms_health: {},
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
