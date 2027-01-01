import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ids, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const PILOT = `/tenders/${ids.tender}/pilot-metrics`;

/** A bid that went out. One text of Final Polish is in it, unless `isPolished` is false. */
function releasedWorld(isPolished = true) {
  const world = sampleWorld();
  world.finalPolish.bid_pack = {
    file_name: "Bid - round 1.zip",
    size_bytes: 1,
    section_files: 0,
    released_at: Date.parse("2027-02-26T09:00:00Z"),
  };
  for (const [at, item] of world.finalPolish.suggestions.entries()) {
    item.state = isPolished && at === 0 ? "released" : "rejected";
  }
  return world;
}

const blindTest = async () => within(await screen.findByRole("region", { name: "Blind test of the released bid" }));

describe("Pilot metrics screen", () => {
  it("fr_100_and_fr_105_shows_honest_synthetic_disclosure_department_ratings_benchmarks_and_aibom", async () => {
    await renderApp({ path: PILOT });
    expect(await screen.findByRole("heading", { level: 1, name: "Pilot metrics" })).toBeTruthy();
    expect(screen.getByText("Synthetic dataset — no production tenders run")).toBeTruthy();

    const useful = screen.getByRole("region", { name: /Past documents that helped, by department/ });
    expect(useful.textContent).toContain("QA/QC");
    expect(useful.textContent).toContain("HSE");
    expect(useful.textContent).toContain("Finance");
    expect(useful.textContent).toContain("Core Technical");
    expect(useful.textContent).toContain("Legal, HR and National Content");
    expect(within(useful).getAllByRole("img").length).toBeGreaterThanOrEqual(5);
    expect(useful.querySelectorAll("pattern").length).toBeGreaterThanOrEqual(3);

    const blind = screen.getByRole("region", { name: "Blind test of the released bid" });
    expect(within(blind).getByText("You can save the packs once the bid is released.")).toBeTruthy();
    expect(within(blind).queryByRole("button")).toBeNull();

    const bench = screen.getByRole("region", { name: /Accuracy and speed tests/ });
    expect(bench.textContent).toContain("5.43 tok/s");
    expect(bench.textContent).toContain("23/23");
    expect(bench.textContent).toContain("Synthetic");

    const models = screen.getByRole("region", { name: /AI models on this PC/ });
    expect(models.textContent).toContain("Qwen3-8B-Q4_K_M.gguf");
    expect(models.textContent).toContain("bge-m3-q8_0.gguf");
    expect(models.textContent).toContain("Known");
    expect(models.textContent).toContain("Unknown (refused)");
  });

  it("an_13_an_14_an_17_an_20_shows_k_anon_rollup_telemetry_and_signed_export", async () => {
    const user = userEvent.setup();
    const createUrl = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-analytics");
    const revokeUrl = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    const world = sampleWorld();
    world.pilotMetrics.suppressed_roi_cohorts = 2;
    await renderApp({ path: PILOT, world });
    await screen.findByRole("heading", { level: 1, name: "Pilot metrics" });

    expect(screen.getByText(/fewer than 5 tenders: 2/)).toBeTruthy();
    expect(screen.getByRole("region", { name: /Work of the AI on this PC/ })).toBeTruthy();
    expect(screen.getByRole("region", { name: /Reminders and reviews/ })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Download signed JSON" }));
    expect(await screen.findByText(/The signed JSON file was downloaded/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Download signed CSV" }));
    expect(await screen.findByText(/The signed CSV file was downloaded/)).toBeTruthy();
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
    expect(screen.getByText("The AI has not run on this PC yet.")).toBeTruthy();
    expect(screen.getByText("0.082 / 0.041 / 91%")).toBeTruthy();
  });

  it("fr_100_the_authority_imports_an_accuracy_report_and_a_wrong_file_is_refused", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: PILOT });
    const task = await openTask(user, "Import an accuracy report");
    const file = task.getByLabelText("Report file");
    const form = file.closest("form");
    if (!form) throw new Error("the file is not in a form");
    // jsdom cannot see a file that user-event chose, so its own check would stop the form.
    form.noValidate = true;
    await user.type(task.getByLabelText("Search that was tested"), "words and meaning");
    await user.upload(file, new File(["{}"], "other.json", { type: "application/json" }));
    await user.click(task.getByRole("button", { name: "Import the report" }));
    expect(await task.findByText(/The report was not imported/)).toBeTruthy();

    const ratio = { part: 12, whole: 12 };
    const report = {
      set: "july",
      overall: { mandatory_recall: ratio, decoys_not_found: ratio, confident_wrong_met: 0 },
    };
    await user.upload(file, new File([JSON.stringify(report)], "report.json", { type: "application/json" }));
    await user.click(task.getByRole("button", { name: "Import the report" }));
    expect(await task.findByText("The report was imported.")).toBeTruthy();
    expect(screen.getByRole("rowheader", { name: /kotev-eval july set/ })).toBeTruthy();
    expect(core.calls.findLast((call) => call.command === "import_eval_report")?.args).toMatchObject({
      datasetKind: "synthetic",
      mode: "words and meaning",
      medianToksHundredths: null,
      peakRssMib: null,
    });
    await expectNoAxeViolations();
  });

  it("fr_100_the_authority_saves_a_pack_for_each_evaluator_and_the_first_one_fixes_the_agreed_gap", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: PILOT, world: releasedWorld() });
    const panel = await blindTest();
    const gap = panel.getByLabelText("Largest difference you accept, in points");
    expect(gap).toHaveProperty("value", "10");
    await user.clear(gap);
    await user.click(panel.getByRole("button", { name: "Save the pack…" }));
    expect(core.calls.some((call) => call.command === "save_blind_pack")).toBe(false);
    await user.type(gap, "8");
    await user.click(panel.getByRole("button", { name: "Save the pack…" }));
    expect(await panel.findByText(/^Saved as .* - evaluator 1\.zip\.$/)).toBeTruthy();
    expect(await panel.findByText(/^Largest difference you accept, in points: 8\./)).toBeTruthy();
    expect(panel.queryByLabelText("Largest difference you accept, in points")).toBeNull();

    await user.selectOptions(panel.getByLabelText("Evaluator"), "2");
    await user.selectOptions(panel.getByLabelText("Language of the instructions"), "fr");
    await user.click(panel.getByRole("button", { name: "Save the pack…" }));
    expect(await panel.findByText(/^Saved as .* - evaluator 2\.zip\.$/)).toBeTruthy();
    const saved = core.calls.filter((call) => call.command === "save_blind_pack").map((call) => call.args);
    expect(saved).toEqual([
      { tenderId: ids.tender, evaluator: 1, agreedGapBp: 800, language: "en" },
      { tenderId: ids.tender, evaluator: 2, agreedGapBp: 800, language: "fr" },
    ]);
    await expectNoAxeViolations();
  });

  it("fr_100_the_test_opens_as_soon_as_the_bid_is_released", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    await renderApp({ path: PILOT, world, now });
    expect((await blindTest()).getByText("You can save the packs once the bid is released.")).toBeTruthy();
    await user.click(screen.getByRole("link", { name: "Final Polish" }));
    await user.click(await screen.findByRole("button", { name: "Approve & Release bid" }));
    await user.click(await screen.findByRole("button", { name: "Release the bid" }));
    await screen.findByText(/Accepted insertions are sealed/);
    await user.click(screen.getByRole("link", { name: "Pilot metrics" }));
    expect(await (await blindTest()).findByRole("button", { name: "Save the pack…" })).toBeTruthy();
  });

  it("fr_100_a_sheet_that_came_back_is_counted_or_the_reason_is_given", async () => {
    const user = userEvent.setup();
    const world = releasedWorld();
    world.blindGaps = { [world.finalPolish.round]: 1_000 };
    await renderApp({ path: PILOT, world });
    const panel = await blindTest();
    const read = () => user.click(panel.getByRole("button", { name: "Read in a score sheet…" }));

    world.pickedSheet = { outcome: "not_ours" };
    await read();
    expect(await panel.findByText(/^This file is no score sheet of this tender/)).toBeTruthy();
    world.pickedSheet = { outcome: "unfinished", rows: [3, 7] };
    await read();
    expect(await panel.findByText(/one of the versions: 3, 7\. Nothing was counted/)).toBeTruthy();
    world.pickedSheet = { outcome: "unfinished", rows: Array.from({ length: 40 }, (_, at) => at + 1) };
    await read();
    expect(await panel.findByText(/14, 15, …\. Nothing was counted/)).toBeTruthy();
    world.pickedSheet = null;
    await read();
    await waitFor(() => expect(panel.queryByText(/Nothing was counted/)).toBeNull());

    delete world.pickedSheet;
    await read();
    expect(await panel.findByText("The scores of evaluator 1 are in the table.")).toBeTruthy();
    await read();
    expect(await panel.findByText("The scores of evaluator 2 are in the table.")).toBeTruthy();
    const row = await panel.findByRole("rowheader", {
      name: new RegExp(`${world.finalPolish.tender_title}.*evaluator 2`),
    });
    expect(row.closest("tr")?.textContent).toContain("79%");
    expect(panel.getByRole("option", { name: "Evaluator 1 (sheet is read in)" })).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_100_a_pack_that_failed_shows_whether_the_accepted_difference_is_fixed", async () => {
    const user = userEvent.setup();
    let fails = true;
    await renderApp({
      path: PILOT,
      world: releasedWorld(),
      around: (transport) => async (command, args) => {
        const reply = await transport(command, args);
        if (command !== "save_blind_pack" || !fails) return reply;
        fails = false;
        throw { code: "unavailable" };
      },
    });
    const panel = await blindTest();
    await user.click(panel.getByRole("button", { name: "Save the pack…" }));
    expect(await panel.findByText(/^The pack was not saved/)).toBeTruthy();
    expect(await panel.findByText(/^Largest difference you accept, in points: 10\./)).toBeTruthy();
  });

  it("fr_100_a_bid_that_was_sent_back_still_takes_the_sheets_of_its_last_round", async () => {
    const user = userEvent.setup();
    const world = releasedWorld();
    world.finalPolish.bid_pack = null;
    world.blindGaps = { [world.finalPolish.round]: 1_000 };
    await renderApp({ path: PILOT, world });
    const panel = await blindTest();
    expect(panel.getByText("You can save the packs once the bid is released.")).toBeTruthy();
    expect(panel.queryByRole("button", { name: "Save the pack…" })).toBeNull();
    await user.click(panel.getByRole("button", { name: "Read in a score sheet…" }));
    expect(await panel.findByText("The scores of evaluator 1 are in the table.")).toBeTruthy();
  });

  it("fr_100_a_new_round_asks_for_the_accepted_difference_again", async () => {
    const world = releasedWorld();
    world.blindGaps = { [world.finalPolish.round]: 1_000 };
    world.finalPolish.round += 1;
    await renderApp({ path: PILOT, world });
    expect((await blindTest()).getByLabelText("Largest difference you accept, in points")).toBeTruthy();
  });

  it("fr_100_a_bid_that_final_polish_did_not_change_has_no_blind_test", async () => {
    await renderApp({ path: PILOT, world: releasedWorld(false) });
    const panel = await blindTest();
    expect(panel.getByText(/^Final Polish answered no line of the score sheet/)).toBeTruthy();
    expect(panel.queryByRole("button")).toBeNull();
    // The scores of other tenders stay in view, also the one that found no answer to a clause.
    const other = panel.getByRole("rowheader", { name: /evaluator 2/ }).closest("tr");
    expect(other?.textContent).toContain("11.6, more than the 10 you accept");
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const world = releasedWorld();
      const { missingKeys, unmount } = await renderApp({ path: PILOT, language, world });
      if (language === "fr") {
        expect(await screen.findByText(/Aucune évaluation pilote réelle/)).toBeTruthy();
        expect(screen.getByText(/Génération locale \(palier 16\sGo\)/)).toBeTruthy();
        expect(screen.getByText(/5,43\stok\/s en médiane/)).toBeTruthy();
        expect(screen.getAllByText(/Non épinglé\s:/)).toHaveLength(2);
      }
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
