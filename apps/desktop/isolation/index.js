// A plain script, because ES modules do not load in the isolation frame.
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
// A tender's ID is its Work Pack's: the SHA-256 name of its creation event.
const HASH = /^[0-9a-f]{64}$/;
const CODE_SYMBOLS = /^[0-9A-Za-z]{32}$/;
const PLAIN_DATE = /^\d{4}-\d{2}-\d{2}$/;
const REQ_STATUS = new Set(["extracted", "assigned", "in_progress", "met", "partly_met", "not_met", "not_found"]);
const EVIDENCE_FORM = new Set(["extract", "whole_file"]);
const MAX_DIRECTORY_BYTES = 64 * 1024;
const MAX_TEXT_LENGTH = 200;
const isId = (value) => typeof value === "string" && UUID.test(value);
const isName = (value) => typeof value === "string" && HASH.test(value);
const isPage = (value) => Number.isInteger(value) && value >= 1;
const isBool = (value) => typeof value === "boolean";
const isCode = (value) => typeof value === "string" && CODE_SYMBOLS.test(value);
const isByte = (value) => Number.isInteger(value) && value >= 0 && value <= 255;
const isDirectory = (value) => Array.isArray(value) && value.length <= MAX_DIRECTORY_BYTES && value.every(isByte);
const isShortText = (value) => typeof value === "string" && value.length <= MAX_TEXT_LENGTH && !/[\p{Cc}]/u.test(value);
const isNonEmptyShortText = (value) => isShortText(value) && value.trim().length > 0;
const isReqStatus = (value) => typeof value === "string" && REQ_STATUS.has(value);
const isEvidenceForm = (value) => typeof value === "string" && EVIDENCE_FORM.has(value);
const isOptDate = (value) => value === null || (typeof value === "string" && PLAIN_DATE.test(value));

const ARGUMENTS = {
  session: {},
  sync_status: {},
  authority_desk: { tenderId: isName },
  my_section: { tenderId: isName },
  open_source: { docId: isId, page: isPage },
  this_pc: {},
  pin_authority: { directory: isDirectory, fingerprintCode: isCode },
  readiness_detail: { tenderId: isName },
  final_polish: { tenderId: isName },
  decide_suggestion: { tenderId: isName, suggestionId: isId, accepted: isBool },
  release_bid: { tenderId: isName },
  alerts_delivery: { tenderId: isName },
  pilot_metrics: { tenderId: isName },
  heritage_search: { tenderId: isName, query: isShortText },
  update_requirement_status: { tenderId: isName, reqId: isId, status: isReqStatus },
  attach_evidence: {
    tenderId: isName,
    reqId: isId,
    contentHash: isName,
    form: isEvidenceForm,
    docDate: isOptDate,
    expiresOn: isOptDate,
  },
  log_missing_item: { tenderId: isName, reqId: isId, brief: isNonEmptyShortText, dueDate: isOptDate },
  set_section_publishable: { tenderId: isName, publishable: isBool },
};

function allowed(message) {
  // Plugin messages are left to the capability check in Rust; app commands are checked here.
  if (!Object.hasOwn(ARGUMENTS, message.cmd)) return true;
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
