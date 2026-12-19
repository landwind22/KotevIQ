import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ids } from "../../bindings/memory";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const PILOT = `/tenders/${ids.tender}/pilot-metrics`;

describe("Pilot metrics screen", () => {
  it("fr_100_and_fr_105_shows_honest_synthetic_disclosure_department_ratings_benchmarks_and_aibom", async () => {
    await renderApp({ path: PILOT });
    expect(await screen.findByRole("heading", { level: 1, name: "Pilot metrics" })).toBeTruthy();
    expect(screen.getByText("Synthetic dataset — no production tenders run")).toBeTruthy();

    const useful = screen.getByRole("region", { name: /Useful and forgotten documents by department/ });
    expect(useful.textContent).toContain("QA/QC");
    expect(useful.textContent).toContain("HSE");
    expect(useful.textContent).toContain("Finance");
    expect(useful.textContent).toContain("Core Technical");
    expect(useful.textContent).toContain("Legal, HR and National Content");

    const agreement = screen.getByRole("region", { name: /Compliance Rail vs blind evaluator agreement/ });
    expect(agreement.textContent).toContain("t01 — Pipeline EPC");
    expect(agreement.textContent).toContain("Agreed");

    const bench = screen.getByRole("region", { name: /Blind protocol and local CPU benchmark ledger/ });
    expect(bench.textContent).toContain("5.43 tok/s");
    expect(bench.textContent).toContain("23/23");

    const models = screen.getByRole("region", { name: /Local AI model integrity and AIBOM/ });
    expect(models.textContent).toContain("Qwen3-8B-Q4_K_M.gguf");
    expect(models.textContent).toContain("bge-m3-q8_0.gguf");
    expect(models.textContent).toContain("Pinned SHA-256");
    expect(models.textContent).toContain("Unpinned (refused)");
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: PILOT, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
