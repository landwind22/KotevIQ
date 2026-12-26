import { createMemoryHistory } from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import type { UserEvent } from "@testing-library/user-event";
import axe from "axe-core";
import { expect } from "vitest";
import { App } from "../app/App";
import { createApi } from "../bindings/api";
import { type MemoryWorld, memoryCore, SAMPLE_NOW, sampleWorld } from "../bindings/memory";
import type { Language } from "../shared/i18n/format";

/** A cold screen (module transforms, the router's first load) can take seconds on a busy machine. */
export const COLD = { timeout: 10_000 };

export async function renderApp({
  world = sampleWorld(),
  path = "/",
  language = "en",
  now = SAMPLE_NOW,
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
  await waitFor(() => expect(screen.getByRole("heading", { level: 1 })).toBeTruthy(), COLD);
  return { ...utils, core, history, missingKeys };
}

/** Answers the open confirmation with the button of this name. Whatever the answer, the focus stays on the screen. */
export async function answer(user: UserEvent, name: string) {
  const dialog = await screen.findByRole("alertdialog");
  await user.click(within(dialog).getByRole("button", { name }));
  await waitFor(() => expect(document.querySelector("main")?.contains(document.activeElement)).toBe(true));
}

/** WCAG 2.2 A and AA rules over the whole document, portals included. */
export async function expectNoAxeViolations() {
  const results = await axe.run(document.body, {
    runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] },
  });
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}
