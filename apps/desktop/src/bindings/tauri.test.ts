import { describe, expect, it, vi } from "vitest";
import { coreTransport } from "./core";
import { tauriTransport } from "./tauri";

const invoke = vi.hoisted(() => vi.fn(async () => ({ online: true, last_synced_at: null })));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

describe("the shell transport", () => {
  it("sends the command name and arguments to the Rust core unchanged", async () => {
    await expect(tauriTransport("my_section", { tenderId: "t" })).resolves.toEqual({
      online: true,
      last_synced_at: null,
    });
    expect(invoke).toHaveBeenCalledWith("my_section", { tenderId: "t" });
  });

  it("is chosen only for the shell build", () => {
    expect(coreTransport()).not.toBe(tauriTransport);
    vi.stubEnv("MODE", "shell");
    expect(coreTransport()).toBe(tauriTransport);
    vi.unstubAllEnvs();
  });
});
