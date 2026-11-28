// The isolation hook: every IPC message from the interface passes through here before Tauri
// encrypts it for the core. A message for one of the app's own commands must carry exactly the
// arguments that command takes: identifiers and page numbers, never a path or free text. Any
// other message to an app command is rerouted to a command that does not exist, so the call is
// rejected instead of reaching the core. Plugin messages are left to the capability check in
// Rust. A plain script, because ES modules do not load in the isolation frame.
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
// A tender's ID is its Work Pack's: the SHA-256 name of its creation event.
const HASH = /^[0-9a-f]{64}$/;
const isId = (value) => typeof value === "string" && UUID.test(value);
const isName = (value) => typeof value === "string" && HASH.test(value);
const isPage = (value) => Number.isInteger(value) && value >= 1;

const ARGUMENTS = {
  session: {},
  sync_status: {},
  authority_desk: { tenderId: isName },
  my_section: { tenderId: isName },
  open_source: { docId: isId, page: isPage },
};

function allowed(message) {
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
