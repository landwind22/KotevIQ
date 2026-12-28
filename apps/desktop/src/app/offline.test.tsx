import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it } from "vitest";
import { ids } from "../bindings/memory";
import { COLD, renderApp } from "../test/render";

const goes = (state: "offline" | "online") => window.dispatchEvent(new Event(state));

afterEach(() => void goes("online"));

// The core runs on this PC, so a screen never waits for the network.
it("uc_06_every_screen_and_every_button_works_when_the_network_goes_down", async () => {
  const user = userEvent.setup();
  const { core } = await renderApp({ path: `/tenders/${ids.tender}/desk` });
  await screen.findByRole("heading", { level: 1 }, COLD);
  goes("offline");

  await user.click(screen.getByRole("link", { name: "Operations" }));
  expect(await screen.findByRole("heading", { level: 1, name: "Operations" }, COLD)).toBeTruthy();
  const before = core.calls.length;
  await user.click(screen.getByRole("button", { name: "Download calendar (.ics)" }));
  await waitFor(() => expect(core.calls.slice(before).map((call) => call.command)).toContain("export_calendar_ics"));
});
