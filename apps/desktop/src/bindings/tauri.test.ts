import { describe, expect, it, vi } from "vitest";
import { coreClock, coreTransport } from "./core";
import { SAMPLE_NOW } from "./memory";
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

  it("runs a dev build on the sample tender's own date, at real speed, and the shell on the real clock", () => {
    vi.useFakeTimers({ now: Date.parse("2026-12-03T10:00:00Z") });
    const sample = coreClock();
    expect(sample()).toBe(SAMPLE_NOW);
    vi.advanceTimersByTime(90_000);
    expect(sample()).toBe(SAMPLE_NOW + 90_000);
    vi.stubEnv("MODE", "shell");
    expect(coreClock()()).toBe(Date.parse("2026-12-03T10:01:30Z"));
    vi.unstubAllEnvs();
    vi.useRealTimers();
  });
});
