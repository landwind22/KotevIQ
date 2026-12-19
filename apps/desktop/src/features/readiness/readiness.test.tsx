import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const READINESS = `/tenders/${ids.tender}/readiness`;

describe("Readiness detail screen", () => {
  it("renders the readiness trajectory, cross-department matrix, documents, and milestones", async () => {
    await renderApp({ path: READINESS });
    expect(await screen.findByRole("heading", { level: 1, name: "Readiness detail" })).toBeTruthy();
    expect(
      screen.getByRole("img", {
        name: /Historical Compliance Rail readiness percentages with 60% INTERMEDIATE and 99% GO thresholds/,
      }),
    ).toBeTruthy();
    const matrix = screen.getByRole("region", { name: "Cross-department compliance matrix" });
    expect(matrix.textContent).toContain("ISO 9001 certificate");
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).toContain("Nigerian Content Plan");
    const docs = screen.getByRole("region", { name: "Tender pack documents and readability" });
    expect(docs.textContent).toContain("ITT Volume 1 - Instructions and Requirements.pdf");
    expect(docs.textContent).toContain("2 unreadable pages require manual verification");
  });

  it("filters by department, open gates, expired evidence, and text search, and opens the source drawer", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    await user.selectOptions(screen.getByLabelText("Filter"), "gates");
    const matrix = screen.getByRole("region", { name: "Cross-department compliance matrix" });
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).toContain("Nigerian Content Plan");
    expect(matrix.textContent).not.toContain("hydrostatic test procedure");

    await user.selectOptions(screen.getByLabelText("Department"), "hse");
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).not.toContain("Nigerian Content Plan");

    await user.click(within(matrix).getByRole("button", { name: /Open clause 6\.2\.1, p\. 21/ }));
    const dialog = await screen.findByRole("dialog", { name: "ITT Volume 1 - Instructions and Requirements.pdf" });
    expect(dialog.textContent).toContain("Document SHA-256 fingerprint");
    expect(dialog.textContent).toContain("The bidder shall hold a valid ISO 45001 certificate.");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows Addendum 1 superseded clauses, Finance requirements, and deadline changes in post_addendum", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("post_addendum", "authority");
    await renderApp({ world, now, path: READINESS });
    expect(screen.getByText(/Addendum 1 extended bid closing by four calendar days/)).toBeTruthy();

    await user.selectOptions(screen.getByLabelText("Department"), "finance");
    const matrix = screen.getByRole("region", { name: "Cross-department compliance matrix" });
    expect(matrix.textContent).toContain("bank-issued bid security equal to 2%");

    await user.selectOptions(screen.getByLabelText("Department"), "all");
    await user.selectOptions(screen.getByLabelText("Filter"), "superseded");
    expect(matrix.textContent).toContain("Superseded (replaced by newer clause)");
    expect(matrix.textContent).toContain("Withdrawn by addendum");
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: READINESS, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
