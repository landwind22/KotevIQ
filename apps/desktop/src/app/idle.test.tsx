import { screen as page, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import shell from "../../src-tauri/src/shell.rs?raw";
import { ids, leadWorld, releaseSampleBid, sampleWorld } from "../bindings/memory";
import { COLD, renderApp } from "../test/render";
import { SCREENS_BY_ROLE } from "./screens";

/** The commands that the core answers without counting them as activity of the person. */
const passive = new Set(
  [...shell.matchAll(/async fn (\w+)\([^{]*\{[^{}]*on_core_passive\(/g)].map((match) => match[1]),
);

beforeEach(() => void vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => void vi.useRealTimers());

// Every other command moves the idle limit, so a screen that asks by itself would hold the PC open for ever.
it.each([
  ...SCREENS_BY_ROLE.authority.map((screen) => ["authority", screen] as const),
  ...SCREENS_BY_ROLE.department_lead.map((screen) => ["lead", screen] as const),
])("fr_74_a_%s_who_leaves_%s_open_lets_the_passcode_lock_close", async (role, screen) => {
  expect(passive).toContain("sync_status");
  const world = role === "lead" ? leadWorld() : sampleWorld();
  releaseSampleBid(world);
  const { core } = await renderApp({ world, path: `/tenders/${ids.tender}/${screen}` });
  await vi.advanceTimersByTimeAsync(2_000);
  const opened = core.calls.length;
  await vi.advanceTimersByTimeAsync(5 * 60_000);
  const asked = new Set(core.calls.slice(opened).map((call) => call.command));
  expect(asked).toContain("sync_status");
  expect([...asked].filter((command) => !passive.has(command))).toEqual([]);
});

it("fr_74_reading_several_files_does_not_hold_the_passcode_lock_open", async () => {
  const files = ["A.md", "B.md", "C.md"].map((name) => new File([`7.1 The bidder shall keep ${name}.`], name));
  const { core } = await renderApp({ path: `/tenders/${ids.tender}/operations`, files });
  (await page.findByRole("button", { name: "Choose files and read them" }, COLD)).click();
  const reads = () => core.calls.flatMap((call, at) => (call.command === "ingest_tender_file" ? [at] : []));
  await waitFor(() => expect(reads()).toHaveLength(3), COLD);
  const [first = 0, , last = 0] = reads();
  const asked = core.calls.slice(first, last + 1).map((call) => call.command);
  expect(asked.filter((command) => !passive.has(command))).toEqual([]);
});
