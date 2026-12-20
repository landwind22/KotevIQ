import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ids, sampleWorld } from "../../bindings/memory";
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
    expect(within(useful).getAllByRole("img").length).toBeGreaterThanOrEqual(5);
    expect(useful.querySelectorAll("pattern").length).toBeGreaterThanOrEqual(3);

    const agreement = screen.getByRole("region", { name: /Compliance Rail vs blind evaluator agreement/ });
    expect(agreement.textContent).toContain("t01 — Pipeline EPC");
    expect(agreement.textContent).toContain("Agreed");
    expect(agreement.textContent).toContain("Cohen's κ");

    const bench = screen.getByRole("region", { name: /Blind protocol and local CPU benchmark ledger/ });
    expect(bench.textContent).toContain("5.43 tok/s");
    expect(bench.textContent).toContain("23/23");
    expect(bench.textContent).toContain("Synthetic");

    const models = screen.getByRole("region", { name: /Local AI model integrity and AIBOM/ });
    expect(models.textContent).toContain("Qwen3-8B-Q4_K_M.gguf");
    expect(models.textContent).toContain("bge-m3-q8_0.gguf");
    expect(models.textContent).toContain("Pinned SHA-256");
    expect(models.textContent).toContain("Unpinned (refused)");
  });

  it("an_06_an_13_an_14_an_17_an_20_imports_scorecards_shows_k_anon_rollup_telemetry_and_signed_export", async () => {
    const user = userEvent.setup();
    const createUrl = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-analytics");
    const revokeUrl = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    const world = sampleWorld();
    world.pilotMetrics.suppressed_roi_cohorts = 2;
    await renderApp({ path: PILOT, world });
    await screen.findByRole("heading", { level: 1, name: "Pilot metrics" });

    expect(screen.getByText(/2 quarterly department cohort\(s\) suppressed/)).toBeTruthy();
    expect(screen.getByRole("region", { name: /Local AI runtime telemetry/ })).toBeTruthy();
    expect(screen.getByRole("region", { name: /Operational analytics & automation hygiene/ })).toBeTruthy();

    const textarea = screen.getByLabelText("Scorecard rows (no tender prose)");
    await user.type(textarea, "/etc/passwd,9900,go,9900,go,true");
    await user.click(screen.getByRole("button", { name: "Import scorecards" }));
    expect(await screen.findByText(/Scorecard import rejected/)).toBeTruthy();

    await user.clear(textarea);
    await user.type(textarea, "Pilot-2026-01,9920,go,9900,go,true");
    await user.click(screen.getByRole("button", { name: "Import scorecards" }));
    expect(await screen.findByText(/Imported 1 scorecard\(s\)/)).toBeTruthy();
    expect(await screen.findByText("Live pilot dataset")).toBeTruthy();

    await user.selectOptions(screen.getByLabelText("Format"), "json");
    await user.clear(textarea);
    await user.click(textarea);
    await user.paste("{bad-json");
    await user.click(screen.getByRole("button", { name: "Import scorecards" }));
    expect(await screen.findByText(/Scorecard import rejected/)).toBeTruthy();

    await user.clear(textarea);
    await user.click(textarea);
    await user.paste(
      JSON.stringify([
        {
          tender_label: "Pilot-2026-02",
          rail_basis_points: 7200,
          rail_band: "intermediate",
          blind_evaluator_basis_points: 7500,
          blind_evaluator_band: "intermediate",
          gates_matched: false,
        },
      ]),
    );
    await user.click(screen.getByRole("button", { name: "Import scorecards" }));
    expect(await screen.findByText("Pilot-2026-02")).toBeTruthy();
    expect(screen.getByText("Disagreed")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Export signed JSON" }));
    expect(await screen.findByText(/Signed JSON analytics bundle exported/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Export signed CSV" }));
    expect(await screen.findByText(/Signed CSV analytics bundle exported/)).toBeTruthy();
    expect(createUrl).toHaveBeenCalledTimes(2);
    expect(revokeUrl).toHaveBeenCalledTimes(2);

    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

  it("renders k>=5 quarterly ROI table, empty telemetry state, pilot benchmark row, and calibration stats", async () => {
    const world = sampleWorld();
    world.pilotMetrics.dept_roi_rollups = [
      { quarter: "2026-Q4", department: "hse", tender_count: 6, useful_forgotten: 11, useful_known: 9, not_useful: 2 },
    ];
    world.pilotMetrics.ai_telemetry = [];
    world.pilotMetrics.benchmark_runs.push({
      fixture_id: "pilot-real-01",
      dataset_kind: "pilot",
      mode: "llama-server (Qwen3-8B)",
      measured_on: "2026-12-20",
      requirements_scored: 80,
      decoy_passed: 0,
      decoy_total: 0,
      confident_wrong_met: 1,
      median_tok_s_hundredths: null,
      peak_rss_mib: null,
      brier_bp: 820,
      ece_bp: 410,
      macro_f1_bp: 9120,
    });
    await renderApp({ path: PILOT, world });
    expect(await screen.findByText("2026-Q4")).toBeTruthy();
    expect(screen.getByText("No local inference or embedding calls recorded on this PC yet.")).toBeTruthy();
    expect(screen.getByText("0.082 / 0.041 / 91%")).toBeTruthy();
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
