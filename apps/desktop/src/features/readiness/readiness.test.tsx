import { fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, releaseSampleBid, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { addRequirements, answer, expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const READINESS = `/tenders/${ids.tender}/readiness`;

describe("Readiness detail screen", () => {
  it("fr_81_the_authority_sees_the_compliance_matrix_split_by_department", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const matrix = await screen.findByRole("region", { name: "Requirements of every department" });
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).toContain("Nigerian Content Plan");
    await user.selectOptions(screen.getByLabelText("Department"), "hse");
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).not.toContain("Nigerian Content Plan");
  });

  it("renders the readiness trajectory, cross-department matrix, documents, and milestones", async () => {
    await renderApp({ path: READINESS });
    expect(await screen.findByRole("heading", { level: 1, name: "Readiness detail" })).toBeTruthy();
    expect(
      screen.getByRole("img", {
        name: "Score without the gates over time, with lines at 60%, 80% and 90%",
      }),
    ).toBeTruthy();
    const matrix = screen.getByRole("region", { name: "Requirements of every department" });
    expect(matrix.textContent).toContain("ISO 9001 certificate");
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).toContain("Nigerian Content Plan");
    const docs = screen.getByRole("region", { name: "Tender documents" });
    expect(docs.textContent).toContain("ITT Volume 1 - Instructions and Requirements.pdf");
    expect(docs.textContent).toContain("2 pages could not be read. Check them by hand.");
  });

  it("filters by department, open gates, expired evidence, and text search, and opens the source drawer", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    await user.selectOptions(screen.getByLabelText("Filter"), "gates");
    const matrix = screen.getByRole("region", { name: "Requirements of every department" });
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).toContain("Nigerian Content Plan");
    expect(matrix.textContent).not.toContain("hydrostatic test procedure");

    await user.selectOptions(screen.getByLabelText("Department"), "hse");
    expect(matrix.textContent).toContain("valid ISO 45001 certificate");
    expect(matrix.textContent).not.toContain("Nigerian Content Plan");

    await user.click(within(matrix).getByRole("button", { name: /Open clause 6\.2\.1, p\. 21/ }));
    const dialog = await screen.findByRole("dialog", { name: "ITT Volume 1 - Instructions and Requirements.pdf" });
    expect(dialog.textContent).toContain("Fingerprint of the document");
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
    const matrix = screen.getByRole("region", { name: "Requirements of every department" });
    expect(matrix.textContent).toContain("bank-issued bid security equal to 2%");

    await user.selectOptions(screen.getByLabelText("Department"), "all");
    await user.selectOptions(screen.getByLabelText("Filter"), "superseded");
    expect(matrix.textContent).toContain("No longer applies (replaced by newer words)");
    expect(matrix.textContent).toContain("Withdrawn by addendum");
  });

  it("an_15_shows_velocity_forecast_5dim_bid_advisory_counterfactuals_and_expiring_evidence", async () => {
    const world = buildScenarioWorld("ready_go", "authority").world;
    await renderApp({ path: READINESS, world });
    expect(await screen.findByRole("region", { name: /Where readiness is heading/ })).toBeTruthy();
    const advisory = screen.getByRole("region", { name: /Should we bid\?/ });
    expect(advisory.textContent).toContain("Mandatory gates");
    expect(advisory.textContent).toContain("Historical win rate");
    expect(advisory.textContent).toContain("Shown after 5 past tenders.");
    expect(screen.getByRole("heading", { level: 3, name: /Evidence that expires soon/ })).toBeTruthy();
  });

  it("an_15_renders_expiring_evidence_ci_history_and_no_bid_watch_counterfactuals", async () => {
    const { world, now } = buildScenarioWorld("post_addendum", "authority");
    world.readinessDetail.expiring_evidence = [
      {
        req_id: ids.req.iso45001,
        section_id: ids.section.hse,
        evidence_id: "01950000-0000-7000-8000-000000000081",
        expires_on: "2027-01-31",
        days_remaining: -26,
        expires_before_deadline: true,
        blocks_gate: true,
      },
      {
        req_id: ids.req.hsePlan,
        section_id: ids.section.hse,
        evidence_id: "01950000-0000-7000-8000-000000000082",
        expires_on: "2027-03-08",
        days_remaining: 10,
        expires_before_deadline: true,
        blocks_gate: false,
      },
    ];
    world.readinessDetail.bid_advisory = {
      recommendation: "no_bid_watch",
      open_gate_count: 2,
      current_bp: 5100,
      days_to_deadline: 12,
      expiring_evidence_count: 2,
      historical_sample_size: 10,
      historical_win_rate_bp: 6000,
      historical_win_ci_low_bp: 3127,
      historical_win_ci_high_bp: 8318,
      dimensions: [
        { code: "gate_compliance", status: "critical", value_bp: null, detail_count: 2 },
        { code: "readiness_score", status: "critical", value_bp: 5100, detail_count: 0 },
        { code: "schedule_margin", status: "caution", value_bp: 6200, detail_count: 3 },
        { code: "evidence_freshness", status: "caution", value_bp: null, detail_count: 2 },
        { code: "historical_win_rate", status: "strong", value_bp: 6000, detail_count: 10 },
      ],
      counterfactuals: [
        { req_id: ids.req.iso45001, blocks_gate: true, score_impact_bp: 1200 },
        { req_id: ids.req.hsePlan, blocks_gate: false, score_impact_bp: 600 },
      ],
    };
    await renderApp({ path: READINESS, world, now });
    expect(await screen.findByText(/No-Bid watch/)).toBeTruthy();
    expect(screen.getByText(/60% won, from 10 past tenders \(likely between 31% and 83%\)/)).toBeTruthy();
    expect(screen.getByText(/Expired .*26 d ago/)).toBeTruthy();
    expect(screen.getByText(/Expires .*10 d/)).toBeTruthy();
    expect(screen.getByText("+12%")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("an_15_suppresses_forecast_when_fewer_than_three_snapshots_exist", async () => {
    const { world, now } = buildScenarioWorld("post_addendum", "authority");
    world.readinessDetail.forecast = {
      snapshots_used: 2,
      velocity_bp_per_day: null,
      projected_bp_at_deadline: null,
      estimated_days_to_go: null,
      risk: "insufficient_data",
    };
    await renderApp({ path: READINESS, world, now });
    expect(await screen.findByText(/The forecast starts after 3 readings of the score/)).toBeTruthy();
  });

  it("c_04_c_10_the_authority_sets_a_status_with_a_reason_and_the_core_records_both", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: READINESS });
    const task = await openTask(user, "Set a status yourself");
    // Nothing is chosen beforehand, because a mandatory gate closes on this answer alone.
    expect(task.getByLabelText("Requirement")).toHaveProperty("value", "");
    expect(task.getByLabelText("Status")).toHaveProperty("value", "");
    // The window takes no line break in a reason, so the form sends one line.
    await user.type(task.getByLabelText("Your reason"), "I saw the{Enter}signed certificate ");
    await user.click(task.getByRole("button", { name: "Set the status" }));
    expect(core.calls.some((call) => call.command === "override_requirement")).toBe(false);
    await user.selectOptions(
      task.getByLabelText("Requirement"),
      "Clause 6.2.1, page 21: The bidder shall hold a valid ISO 45001 certificate.",
    );
    await user.selectOptions(task.getByLabelText("Status"), "Met");
    await user.click(task.getByRole("button", { name: "Set the status" }));
    expect(await task.findByText("The status of clause 6.2.1 is set, with your reason.")).toBeTruthy();
    expect(core.calls.find((call) => call.command === "override_requirement")?.args).toEqual({
      tenderId: ids.tender,
      reqId: ids.req.iso45001,
      status: "met",
      reason: "I saw the signed certificate",
    });
    await expectNoAxeViolations();
  });

  it("c_10_nobody_but_the_authority_sets_a_status_and_nobody_after_the_bid_is_submitted", async () => {
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    const manager = await renderApp({ path: READINESS, world });
    await screen.findByRole("region", { name: "Requirements of every department" });
    expect(screen.queryByText("Set a status yourself")).toBeNull();
    manager.unmount();
    const submitted = sampleWorld();
    submitted.desk.tender.status = "submitted";
    await renderApp({ path: READINESS, world: submitted });
    await screen.findByRole("region", { name: "Requirements of every department" });
    expect(screen.queryByText("Set a status yourself")).toBeNull();
  });

  it("fr_03_the_bid_manager_moves_a_requirement_to_the_right_section_after_a_warning", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, role: "bid_manager" };
    const { core } = await renderApp({ world, path: READINESS });
    const task = await openTask(user, "Move a requirement to another section");
    const save = task.getByRole("button", { name: "Move the requirement" });
    expect(save).toHaveProperty("disabled", true);
    await user.selectOptions(task.getByLabelText("Requirement"), ids.req.iso45001);
    expect(task.getByText("It is now in HSE.")).toBeTruthy();
    const sections = within(task.getByLabelText("New section")).getAllByRole("option");
    expect(sections.map((option) => option.textContent)).not.toContain("HSE, Tunde Bakare");
    await user.selectOptions(task.getByLabelText("New section"), ids.section.finance);
    await user.click(save);
    expect((await screen.findByRole("alertdialog")).textContent).toContain(
      "It goes from HSE to Finance, and Funmi Adeyemi answers it from now on.",
    );
    await answer(user, "Cancel");
    expect(core.calls.some((call) => call.command === "move_requirement")).toBe(false);
    await user.click(save);
    await answer(user, "Move the requirement");
    expect(await task.findByText(/^Clause .* is now in Finance\.$/)).toBeTruthy();
    const matrix = screen.getByRole("region", { name: "Requirements of every department" });
    const row = within(matrix)
      .getAllByRole("row")
      .find((line) => line.textContent?.includes("valid ISO 45001 certificate"));
    expect(row?.textContent).toMatch(/^Finance/);
    expect(screen.queryByText("Set a milestone")).toBeNull();
    expect(screen.queryByText("Set a status yourself")).toBeNull();
  });

  it("c_10_the_bid_manager_reads_why_a_status_of_the_authority_keeps_a_requirement_in_place", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, role: "bid_manager" };
    const decided = world.desk.requirements.find((r) => r.req_id === ids.req.iso45001);
    if (!decided) throw new Error("fixture changed");
    decided.override_reason = "The copy is out of date";
    await renderApp({ world, path: READINESS });
    const task = await openTask(user, "Move a requirement to another section");
    await user.selectOptions(task.getByLabelText("Requirement"), ids.req.iso45001);
    await user.selectOptions(task.getByLabelText("New section"), ids.section.finance);
    expect(task.getByText(/so only the Authority can move it/)).toBeTruthy();
    expect(task.getByRole("button", { name: "Move the requirement" })).toHaveProperty("disabled", true);
  });

  it("fr_03_a_released_bid_says_why_no_requirement_moves", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    releaseSampleBid(world);
    await renderApp({ world, path: READINESS });
    const task = await openTask(user, "Move a requirement to another section");
    expect(task.getByText(/a section owner sends the release back first/)).toBeTruthy();
    expect(task.queryByRole("button")).toBeNull();
  });

  it("n_03_the_authority_sets_a_milestone_and_changes_it_on_the_clock_of_the_tender", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: READINESS });
    const milestones = within(await screen.findByRole("region", { name: "Milestones and changes of deadline" }));
    const task = await openTask(user, "Set a milestone");
    const save = task.getByRole("button", { name: "Save the milestone" });
    await user.type(task.getByLabelText("Name"), "Price review");
    for (const [local, problem] of [
      ["2027-01-05T09:00", /This time has passed/],
      ["2027-12-05T09:00", /has to come before the submission deadline/],
    ] as const) {
      fireEvent.change(task.getByLabelText("Date and time"), { target: { value: local } });
      expect(task.getByText(problem)).toBeTruthy();
      expect(save).toHaveProperty("disabled", true);
    }
    fireEvent.change(task.getByLabelText("Date and time"), { target: { value: "2027-03-02T09:00" } });
    await user.click(save);
    expect(await task.findByText(/^Saved: Price review, .*2 Mar 2027, 09:00/)).toBeTruthy();
    expect(milestones.getAllByText("Price review", { selector: "p" })).toHaveLength(1);
    const [sent] = core.calls.filter((call) => call.command === "set_milestone");
    // 09:00 in Lagos.
    expect(sent?.args).toMatchObject({ milestoneId: null, dueMs: Date.parse("2027-03-02T08:00:00Z") });

    await user.selectOptions(task.getByLabelText("Milestone"), "Price review");
    expect(task.getByLabelText("Date and time")).toHaveProperty("value", "2027-03-02T09:00");
    fireEvent.change(task.getByLabelText("Date and time"), { target: { value: "2027-03-03T09:00" } });
    await user.click(save);
    expect(await task.findByText(/^Saved: Price review, .*3 Mar 2027/)).toBeTruthy();
    expect(milestones.getAllByText("Price review", { selector: "p" })).toHaveLength(1);
  });

  it.each([
    ["en", "Move a requirement to another section", "Set a milestone"],
    ["fr", "Déplacer une exigence vers une autre section", "Fixer un jalon"],
  ] as const)("the_open_tasks_pass_axe_and_miss_no_text_in_%s", async (language, move, milestone) => {
    const user = userEvent.setup();
    const { missingKeys } = await renderApp({ path: READINESS, language });
    await openTask(user, move);
    await openTask(user, milestone);
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });

  it("shows_a_long_matrix_a_part_at_a_time_and_starts_again_with_another_filter", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const before = world.desk.requirements.length;
    addRequirements(world, 90);
    await renderApp({ path: READINESS, world });
    const matrix = await screen.findByRole("region", { name: "Requirements of every department" });
    const rows = () => within(matrix).getAllByRole("rowheader").length;
    expect(rows()).toBe(25);
    await user.click(within(matrix).getByRole("button", { name: "Show 25 more" }));
    expect(rows()).toBe(50);
    await user.click(within(matrix).getByRole("button", { name: "Show all" }));
    expect(rows()).toBe(before + 90);
    // The buttons are gone, so the focus moves to the count and not to the top of the page.
    expect(document.activeElement?.textContent).toBe(`Showing ${before + 90} of ${before + 90}`);
    await user.selectOptions(screen.getByLabelText("Department"), "hse");
    expect(rows()).toBe(25);
    await user.type(screen.getByLabelText("Search clause or quote"), "record number 60.");
    expect(rows()).toBe(1);
    await expectNoAxeViolations();
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const world = sampleWorld();
      world.readinessDetail.deadline_changes.push({
        from_at: Date.parse("2027-03-10T15:00:00Z"),
        from_tz: "Africa/Lagos",
        to_at: Date.parse("2027-03-14T15:00:00Z"),
        to_tz: "Africa/Lagos",
        reason: null,
        changed_at: Date.parse("2027-02-27T11:30:00Z"),
      });
      const { missingKeys, unmount } = await renderApp({ path: READINESS, language, world });
      if (language === "fr") {
        expect(await screen.findByText(/Relevé du rail de conformité n°\s1/)).toBeTruthy();
        expect(screen.getByText("Dernier passage du rail de conformité")).toBeTruthy();
        expect(screen.getByText("Échéance révisée par l’Autorité")).toBeTruthy();
      }
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
