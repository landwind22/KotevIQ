import { createMemoryHistory } from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import type { UserEvent } from "@testing-library/user-event";
import axe from "axe-core";
import { expect } from "vitest";
import { App } from "../app/App";
import { createApi, type Transport } from "../bindings/api";
import {
  ids,
  type MemoryWorld,
  memoryCore,
  recomputeWorldReadiness,
  SAMPLE_NOW,
  sampleWorld,
} from "../bindings/memory";
import type { Language } from "../shared/i18n/format";

/** A cold screen (module transforms, the router's first load) can take seconds on a busy machine. */
export const COLD = { timeout: 10_000 };

export async function renderApp({
  world = sampleWorld(),
  path = "/",
  language = "en",
  now = SAMPLE_NOW,
  around = (transport) => transport,
  files = [],
}: {
  world?: MemoryWorld;
  path?: string;
  language?: Language;
  now?: number;
  /** Stands between the interface and the core, for a test that holds or changes one answer. */
  around?: (transport: Transport) => Transport;
  /** What the user picks each time the file selection opens. None is a cancelled selection. */
  files?: File[];
} = {}) {
  const core = memoryCore(world, async () => files);
  const missingKeys: string[] = [];
  const history = createMemoryHistory({ initialEntries: [path] });
  const utils = render(
    <App
      api={createApi(around(core.transport))}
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

/** Adds `count` open HSE requirements that are all gates, for a tender as long as a real one. */
export function addRequirements(world: MemoryWorld, count: number) {
  const model = world.desk.requirements.find((r) => r.req_id === ids.req.iso45001);
  if (!model) throw new Error("fixture changed");
  for (let n = 1; n <= count; n += 1) {
    world.desk.requirements.push({
      ...structuredClone(model),
      req_id: `01900000-0000-7000-8000-ffff${n.toString(16).padStart(8, "0")}`,
      clause_ref: `90.${n}`,
      quote: `The bidder shall keep safety record number ${n}.`,
    });
  }
  recomputeWorldReadiness(world);
}

/** Opens a closed task by its title and gives what is in it. */
export async function openTask(user: UserEvent, title: string) {
  const heading = await screen.findByRole("heading", { level: 3, name: title });
  await user.click(heading);
  const task = heading.closest("details");
  if (!task) throw new Error(`${title} is not a task that opens`);
  await waitFor(() => expect(task.open).toBe(true));
  return within(task);
}

/** WCAG 2.2 A and AA rules over the whole document, portals included. */
export async function expectNoAxeViolations() {
  const results = await axe.run(document.body, {
    runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] },
  });
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}
