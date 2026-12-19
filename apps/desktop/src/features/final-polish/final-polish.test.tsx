import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const POLISH = `/tenders/${ids.tender}/final-polish`;

describe("Final Polish screen", () => {
  it("air_12_labels_every_ai_suggestion_shows_four_checks_and_enforces_c_09_refusals", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    expect(await screen.findByRole("heading", { level: 1, name: "Final Polish" })).toBeTruthy();
    expect(screen.getByText(/Human-in-the-loop oversight \(EU AI Act Art\. 14 & Art\. 50\)/)).toBeTruthy();

    const inspector = screen.getByRole("region", { name: "Suggestion review and provenance" });
    expect(within(inspector).getByText("AI-drafted suggestion")).toBeTruthy();
    expect(within(inspector).getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", false);

    // Switch to the external Reference Library suggestion and check FR-60 provenance badge.
    const queue = screen.getByRole("region", { name: "Tracked-change queue" });
    await user.click(within(queue).getByRole("button", { name: /Mainline Welding Inspection and Test Plan/ }));
    expect(within(inspector).getByText(/External · Reference Library/)).toBeTruthy();

    // Switch to the unsourced C-09 suggestion: Accept MUST be disabled while Reject remains enabled.
    await user.click(within(queue).getByRole("button", { name: /Five-Year Lost-Time Injury Record/ }));
    expect(within(inspector).getByText(/Blocked by rule C-09/)).toBeTruthy();
    expect(within(inspector).getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
    expect(within(inspector).getByRole("button", { name: "Reject insertion" })).toHaveProperty("disabled", false);

    // Rejecting the blocked suggestion works and updates progress count.
    await user.click(within(inspector).getByRole("button", { name: "Reject insertion" }));
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());
  });

  it("supports keyboard-first review shortcuts and WCAG 2.1.4 shortcut toggle", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const inspector = await screen.findByRole("region", { name: "Suggestion review and provenance" });
    expect(inspector.textContent).toContain("Route Survey & Geotechnical Investigation");

    // J advances to next suggestion, K goes back, A accepts a passing suggestion.
    await user.keyboard("j");
    expect(inspector.textContent).toContain("Mainline Welding Inspection and Test Plan");
    await user.keyboard("k");
    expect(inspector.textContent).toContain("Route Survey & Geotechnical Investigation");
    await user.keyboard("a");
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());

    // Turning off keyboard shortcuts prevents J from navigating (WCAG 2.1.4).
    const toggle = screen.getByRole("button", { name: "Keyboard shortcuts" });
    await user.click(toggle);
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    await user.keyboard("j");
    expect(inspector.textContent).toContain("Route Survey & Geotechnical Investigation");
  });

  it("fr_41_blocks_release_while_gates_are_open_and_allows_release_when_ready_go", async () => {
    const user = userEvent.setup();
    const { unmount } = await renderApp({ path: POLISH });
    expect(screen.getByRole("button", { name: "Approve & Release bid" })).toHaveProperty("disabled", true);
    expect(screen.getByText(/Release blocked by 2 open mandatory gate/)).toBeTruthy();
    unmount();

    const { world, now } = buildScenarioWorld("ready_go", "authority");
    await renderApp({ world, now, path: POLISH });
    const releaseBtn = screen.getByRole("button", { name: "Approve & Release bid" });
    expect(releaseBtn).toHaveProperty("disabled", false);
    await user.click(releaseBtn);
    const releaseSection = screen.getByRole("region", { name: "Authority Approve & Release" });
    expect(await within(releaseSection).findByText(/Accepted insertions are sealed/)).toBeTruthy();
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: POLISH, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
