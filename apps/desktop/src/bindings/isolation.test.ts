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

  const fingerprintCode = "6T65MQW1FSRHSX74EX1GVZ1K90DXSS00";
  const directory = [123, 34, 118, 34, 58, 49, 125];

  it("adr_0039_passes_the_enrolment_commands_with_directory_bytes_and_a_32_symbol_code", () => {
    for (const message of [
      { cmd: "this_pc", payload: {} },
      { cmd: "pin_authority", payload: { directory, fingerprintCode } },
      { cmd: "pin_authority", payload: { directory, fingerprintCode: fingerprintCode.toLowerCase() } },
      { cmd: "pin_authority", payload: { directory: new Array(64 * 1024).fill(0), fingerprintCode } },
    ]) {
      expect(hook(message)).toEqual(message);
    }
  });

  it("adr_0039_reroutes_a_directory_that_is_not_bytes_or_is_over_64_kib_and_a_code_of_another_shape", () => {
    for (const payload of [
      { directory: new Array(64 * 1024 + 1).fill(0), fingerprintCode },
      { directory: [...directory, 256], fingerprintCode },
      { directory: [...directory, -1], fingerprintCode },
      { directory: [...directory, 1.5], fingerprintCode },
      { directory: "eyJ2IjoxfQ==", fingerprintCode },
      { directory: new Uint8Array(directory), fingerprintCode },
      { directory, fingerprintCode: `${fingerprintCode}0` },
      { directory, fingerprintCode: fingerprintCode.slice(1) },
      { directory, fingerprintCode: "6T65M-QW1FS-RHSX7-4EX1G-VZ1K9-0DXSS-00" },
      { directory, fingerprintCode: "C:\\Users\\lead\\directory.json" },
      { directory },
      { directory, fingerprintCode, path: "/home/lead/directory.json" },
    ]) {
      expect(hook({ cmd: "pin_authority", payload }).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "this_pc", payload: { fingerprintCode } }).cmd).toBe("refused_by_isolation");
  });
});
