import { createMemoryHistory } from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { expect } from "vitest";
import { App } from "../app/App";
import { createApi } from "../bindings/api";
import { type MemoryWorld, memoryCore, sampleWorld } from "../bindings/memory";
import type { Language } from "../shared/i18n/format";

/** 26 February 2027, 09:00 UTC: 12 days and 6 hours before the sample deadline. */
export const NOW = Date.parse("2027-02-26T09:00:00Z");

export async function renderApp({
  world = sampleWorld(),
  path = "/",
  language = "en",
  now = NOW,
}: {
  world?: MemoryWorld;
  path?: string;
  language?: Language;
  now?: number;
} = {}) {
  const core = memoryCore(world);
  const missingKeys: string[] = [];
  const history = createMemoryHistory({ initialEntries: [path] });
  const utils = render(
    <App
      api={createApi(core.transport)}
      history={history}
      language={language}
      clock={() => now}
      onMissingKey={(key) => missingKeys.push(key)}
    />,
  );
  // Every screen, the error screen included, has one h1; wait until the route has drawn it.
  // A cold first render (module transforms, the router's first load) can take seconds.
  await waitFor(() => expect(screen.getByRole("heading", { level: 1 })).toBeTruthy(), { timeout: 10_000 });
  return { ...utils, core, history, missingKeys };
}

/** WCAG 2.2 A and AA rules over the whole document, portals included. */
export async function expectNoAxeViolations() {
  const results = await axe.run(document.body, {
    runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] },
  });
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}
