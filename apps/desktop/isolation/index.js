// A plain script, because ES modules do not load in the isolation frame.
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
// A tender's ID is its Work Pack's: the SHA-256 name of its creation event.
const HASH = /^[0-9a-f]{64}$/;
const CODE_SYMBOLS = /^[0-9A-Za-z]{32}$/;
const MAX_DIRECTORY_BYTES = 64 * 1024;
const isId = (value) => typeof value === "string" && UUID.test(value);
const isName = (value) => typeof value === "string" && HASH.test(value);
const isPage = (value) => Number.isInteger(value) && value >= 1;
const isCode = (value) => typeof value === "string" && CODE_SYMBOLS.test(value);
const isByte = (value) => Number.isInteger(value) && value >= 0 && value <= 255;
const isDirectory = (value) => Array.isArray(value) && value.length <= MAX_DIRECTORY_BYTES && value.every(isByte);

const ARGUMENTS = {
  session: {},
  sync_status: {},
  authority_desk: { tenderId: isName },
  my_section: { tenderId: isName },
  open_source: { docId: isId, page: isPage },
  this_pc: {},
  pin_authority: { directory: isDirectory, fingerprintCode: isCode },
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
