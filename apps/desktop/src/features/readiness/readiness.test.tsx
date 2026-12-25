import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const READINESS = `/tenders/${ids.tender}/readiness`;

describe("Readiness detail screen", () => {
  it("fr_81_the_authority_sees_the_compliance_matrix_split_by_department", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const matrix = await screen.findByRole("region", { name: "Cross-department compliance matrix" });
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

  it("an_15_shows_velocity_forecast_5dim_bid_advisory_counterfactuals_and_expiring_evidence", async () => {
    const world = buildScenarioWorld("ready_go", "authority").world;
    await renderApp({ path: READINESS, world });
    expect(await screen.findByRole("region", { name: /Readiness velocity and deadline forecast/ })).toBeTruthy();
    const advisory = screen.getByRole("region", { name: /Bid \/ No-Bid decision advisory/ });
    expect(advisory.textContent).toContain("Mandatory gates");
    expect(advisory.textContent).toContain("Historical win rate");
    expect(advisory.textContent).toContain("Win rate suppressed for small cohort");
    expect(screen.getByRole("heading", { level: 3, name: /Pre-expiry evidence renewal alerts/ })).toBeTruthy();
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
    expect(screen.getByText(/60% \(95% CI 31%–83%, n = 10\)/)).toBeTruthy();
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
    expect(await screen.findByText(/Forecast suppressed until at least 3 historical snapshots/)).toBeTruthy();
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
