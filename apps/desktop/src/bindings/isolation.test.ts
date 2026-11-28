import { describe, expect, it } from "vitest";
import hookSource from "../../isolation/index.js?raw";

type Message = { cmd: string; payload?: unknown };
type Hook = (message: Message) => Message;

// The isolation app is a plain script that sets a global, so the test runs it the same way.
new Function(hookSource)();
const hook = (window as unknown as { __TAURI_ISOLATION_HOOK__: Hook }).__TAURI_ISOLATION_HOOK__;
const tenderId = "82741580994927f847bf653b6b0092409909374dcd16cc2fb9e2d7aad3be8676";
const docId = "01a0c450-6c0a-700a-8000-00000000000a";

describe("the isolation hook", () => {
  it("passes the app's commands with exactly their arguments", () => {
    for (const message of [
      { cmd: "session", payload: {} },
      { cmd: "authority_desk", payload: { tenderId } },
      { cmd: "open_source", payload: { docId, page: 3 } },
      { cmd: "plugin:updater|check", payload: { anything: "the capability decides" } },
    ]) {
      expect(hook(message)).toEqual(message);
    }
  });

  it("c_19_reroutes_a_call_that_carries_a_path_or_an_unknown_argument", () => {
    for (const payload of [
      { tenderId: "C:\\Users\\lead\\Bids\\ITT.pdf" },
      { tenderId, file_path: "/home/lead/itt.pdf" },
      {},
      { tenderId: tenderId.toUpperCase() },
      { tenderId: docId },
    ]) {
      expect(hook({ cmd: "my_section", payload }).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "open_source", payload: { docId, page: 0 } }).cmd).toBe("refused_by_isolation");
    expect(hook({ cmd: "open_source", payload: { docId: tenderId, page: 3 } }).cmd).toBe("refused_by_isolation");
  });
});
