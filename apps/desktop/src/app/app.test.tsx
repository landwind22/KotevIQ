import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, sampleWorld } from "../bindings/memory";
import { APPROVED_PRIVACY_WORDING } from "../shared/privacy";
import { expectNoAxeViolations, renderApp } from "../test/render";

const at = (screenPath: string) => `/tenders/${ids.tender}/${screenPath}`;

describe("App shell", () => {
  it("sends the authority to the desk of the current tender", async () => {
    const { history } = await renderApp();
    await waitFor(() => expect(history.location.pathname).toBe(at("desk")));
  });

  it.each([
    ["readiness", "Readiness detail"],
    ["final-polish", "Final Polish"],
    ["alerts", "Alerts and delivery"],
    ["pilot-metrics", "Pilot metrics"],
  ])("routes %s to a placeholder with its heading and nothing invented", async (path, heading) => {
    await renderApp({ path: at(path) });
    expect(await screen.findByRole("heading", { level: 1, name: heading })).toBeTruthy();
    expect(screen.getByText("This screen is not built yet.")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("shows the approved privacy wording word for word", async () => {
    await renderApp();
    expect(screen.getByText(APPROVED_PRIVACY_WORDING).getAttribute("lang")).toBe("en");
  });

  it("shows the last sync time in the user's zone and says when it is offline", async () => {
    const world = sampleWorld();
    world.sync.online = false;
    await renderApp({ world });
    expect(await screen.findByText("Last synced 08:52, London time")).toBeTruthy();
    expect(screen.getByText(/^Offline\. Everything on this PC still works/)).toBeTruthy();
  });

  it("dates a last sync from another day, so a stale verdict does not look fresh", async () => {
    await renderApp({ now: Date.parse("2027-03-09T10:00:00Z") });
    expect(await screen.findByText("Last synced 26 Feb, 08:52, London time")).toBeTruthy();
  });

  it("switches to French and to the dark theme by keyboard-reachable controls", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.selectOptions(screen.getByLabelText("Language"), "fr");
    expect(await screen.findByRole("heading", { name: "Préparation par section" })).toBeTruthy();
    expect(document.documentElement.lang).toBe("fr");
    const theme = screen.getByRole("button", { name: "Thème sombre" });
    await user.click(theme);
    expect(theme.getAttribute("aria-pressed")).toBe("true");
    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("refuses a reply that breaks the contract instead of showing it", async () => {
    const world = sampleWorld();
    const qaqc = world.desk.readiness.sections[0];
    if (!qaqc) throw new Error("fixture changed");
    qaqc.band = "go";
    await renderApp({ world, path: at("desk") });
    expect(await screen.findByRole("heading", { name: "This screen could not load" })).toBeTruthy();
    expect(screen.queryByText("GO")).toBeNull();
  });
});
