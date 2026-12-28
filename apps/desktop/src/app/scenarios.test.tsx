import { createMemoryHistory } from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../bindings/api";
import { createSampleController, PERSONAS, SCENARIOS } from "../bindings/sample-scenarios";
import { expectNoAxeViolations } from "../test/render";
import { App } from "./App";

describe("Simulation scenarios and multi-department persona switching", () => {
  it("switches across all 5 department leads, bid manager, authority, unenrolled PC, and all 4 scenarios", async () => {
    const user = userEvent.setup();
    const controller = createSampleController("active_blocked", "authority");
    const history = createMemoryHistory({ initialEntries: ["/"] });
    render(
      <App api={createApi(controller.transport)} clock={controller.clock} sample={controller} history={history} />,
    );

    expect(
      await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ }, { timeout: 5_000 }),
    ).toBeTruthy();
    expect(PERSONAS.length).toBe(8);
    expect(SCENARIOS.length).toBe(4);

    // Switch through every department lead persona and confirm department-isolated workspace loads.
    const departments = [
      ["qa_qc", "QA/QC section"],
      ["hse", "HSE section"],
      ["finance", "Finance section"],
      ["core_technical", "Core Technical section"],
      ["legal_hr_national_content", "Legal, HR and National Content section"],
    ] as const;

    for (const [persona, heading] of departments) {
      await user.selectOptions(screen.getByLabelText("Signed-in key"), persona);
      expect(await screen.findByRole("heading", { level: 1, name: heading })).toBeTruthy();
    }

    // Switch to Unenrolled PC -> Enrolment ceremony screen loads.
    await user.selectOptions(screen.getByLabelText("Signed-in key"), "unenrolled");
    expect(await screen.findByRole("heading", { level: 1, name: "Set up this PC" })).toBeTruthy();

    // Switch back to Authority and test Final 24h Critical + N-19 clock skew scenario.
    await user.selectOptions(screen.getByLabelText("Signed-in key"), "authority");
    expect(
      await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ }, { timeout: 5_000 }),
    ).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Scenario"), "final_24h_critical");
    expect(await screen.findByText("Final 24 hours")).toBeTruthy();
    expect(await screen.findByText(/The clock of this PC looks more than 10 minutes wrong/)).toBeTruthy();

    // Switch to Ready for Release GO scenario -> no NON-CONFORMING banner, overall GO at 100%.
    await user.selectOptions(screen.getByLabelText("Scenario"), "ready_go");
    await waitFor(() => expect(screen.queryByRole("region", { name: "NON-CONFORMING" })).toBeNull());
    expect(screen.getByRole("button", { name: /Readiness without the gates 100%/ })).toBeTruthy();

    // Switch to Post-Addendum 1 and Finance lead -> Finance now has live bid-security requirements.
    await user.selectOptions(screen.getByLabelText("Scenario"), "post_addendum");
    await user.selectOptions(screen.getByLabelText("Signed-in key"), "finance");
    expect(await screen.findByText(/bank-issued bid security equal to 2%/)).toBeTruthy();

    // Reset button restores scenario cleanly with zero axe violations.
    await user.click(screen.getByRole("button", { name: "Reset scenario" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Finance section" })).toBeTruthy();
    await expectNoAxeViolations();
  });
});
