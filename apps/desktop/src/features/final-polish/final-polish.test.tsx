import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ids, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { answer, expectNoAxeViolations, renderApp } from "../../test/render";

const POLISH = `/tenders/${ids.tender}/final-polish`;

describe("Final Polish screen", () => {
  it("air_12_labels_every_ai_suggestion_shows_four_checks_and_enforces_c_09_refusals", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    expect(await screen.findByRole("heading", { level: 1, name: "Final Polish" })).toBeTruthy();
    expect(screen.getByText(/You decide on every suggestion/)).toBeTruthy();

    const inspector = screen.getByRole("region", { name: "Review this suggestion" });
    expect(within(inspector).getByText("AI-drafted suggestion")).toBeTruthy();
    expect(within(inspector).getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", false);

    // Switch to the external Reference Library suggestion and check FR-60 provenance badge.
    const queue = screen.getByRole("region", { name: "Suggestions to decide" });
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

  it("c_10_a_held_key_decides_one_suggestion_and_not_the_ones_after_it", async () => {
    const { core } = await renderApp({ path: POLISH });
    await screen.findByRole("region", { name: "Review this suggestion" });
    fireEvent.keyDown(window, { key: "a", repeat: true });
    fireEvent.keyDown(window, { key: "r", repeat: true });
    expect(core.calls.some((call) => call.command === "decide_suggestion")).toBe(false);
    fireEvent.keyDown(window, { key: "a" });
    fireEvent.keyDown(window, { key: "a", repeat: true });
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());
    expect(core.calls.filter((call) => call.command === "decide_suggestion")).toHaveLength(1);
  });

  it("supports keyboard-first review shortcuts and WCAG 2.1.4 shortcut toggle", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const inspector = await screen.findByRole("region", { name: "Review this suggestion" });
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
    expect(screen.getByText(/Open mandatory gates: 2\./)).toBeTruthy();
    unmount();

    const { world, now } = buildScenarioWorld("ready_go", "authority");
    await renderApp({ world, now, path: POLISH });
    const releaseBtn = screen.getByRole("button", { name: "Approve & Release bid" });
    expect(releaseBtn).toHaveProperty("disabled", false);
    await user.click(releaseBtn);
    await answer(user, "Cancel");
    expect(screen.queryByText(/Accepted insertions are sealed/)).toBeNull();
    await user.click(releaseBtn);
    await answer(user, "Release the bid");
    const releaseSection = screen.getByRole("region", { name: "Release the bid" });
    expect(await within(releaseSection).findByText(/Accepted insertions are sealed/)).toBeTruthy();
  });

  it("fr_36_after_a_release_the_authority_saves_the_bid_pack_and_hears_where_it_went", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const { core } = await renderApp({ world, now, path: POLISH });
    const release = await screen.findByRole("region", { name: "Release the bid" });
    expect(within(release).queryByRole("button", { name: "Save the bid pack…" })).toBeNull();
    await user.click(within(release).getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    await user.click(await within(release).findByRole("button", { name: "Save the bid pack…" }));
    expect(core.calls.some((call) => call.command === "save_bid_pack")).toBe(true);
    expect(await within(release).findByText(/^Saved as .* - round 1\.zip\.$/)).toBeTruthy();
    expect(within(release).getByText(/The saved copy is not encrypted/)).toBeTruthy();
    expect(within(release).getByText(/The folder Sections holds 2 sections/)).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_36_says_where_the_bid_pack_is_when_another_pc_released_the_bid", async () => {
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    world.finalPolish.tender_status = "approved";
    await renderApp({ world, now, path: POLISH });
    const release = await screen.findByRole("region", { name: "Release the bid" });
    expect(within(release).getByText(/on the PC that released the bid/)).toBeTruthy();
    expect(within(release).queryByRole("button", { name: "Save the bid pack…" })).toBeNull();
  });

  it("fr_36_names_the_sections_that_the_bid_pack_would_leave_out", async () => {
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    for (const section of world.desk.sections) {
      if (section.department === "hse" || section.department === "finance") section.versions = [];
    }
    await renderApp({ world, now, path: POLISH });
    const release = await screen.findByRole("region", { name: "Release the bid" });
    expect(within(release).getByText(/No draft is published for .*HSE.*The bid pack will not hold it\./)).toBeTruthy();
  });

  it("uc_10_the_authority_sees_who_has_answered_and_releases_again_after_a_section_came_back", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const { core } = await renderApp({ world, now, path: POLISH });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }));
    expect(release.queryByText("Answers of the section owners")).toBeNull();
    await user.click(release.getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    expect(await release.findByText("Answers of the section owners")).toBeTruthy();
    expect(release.getAllByText("No answer yet")).toHaveLength(world.desk.sections.length);
    expect(release.getByText("HSE, Tunde Bakare")).toBeTruthy();
    expect(release.getByText(/Wait for every answer/)).toBeTruthy();
    await expectNoAxeViolations();

    // The HSE lead sends it back on their own PC.
    world.session = { ...world.session, key_id: ids.key.hse, role: "department_lead" };
    const approvalId = world.sections[ids.section.hse]?.release?.approval_id;
    await core.transport("review_release", { sectionId: ids.section.hse, approvalId, accepted: false });
    world.session = { ...world.session, key_id: ids.key.authority, role: "authority" };
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));

    expect(await release.findByText(/Round 1 was sent back by HSE/)).toBeTruthy();
    expect(release.getByText(/No new draft yet from HSE/)).toBeTruthy();
    expect(release.queryByRole("button", { name: "Save the bid pack…" })).toBeNull();
    expect(screen.getByText(/Round 2 · Open/)).toBeTruthy();
    await user.click(release.getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    expect(await release.findByText(/round 2\.zip/)).toBeTruthy();
    expect(release.queryByText(/was sent back/)).toBeNull();
  });

  it("uc_10_a_release_sent_back_while_the_screen_is_open_takes_the_bid_pack_away", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { world, now } = buildScenarioWorld("ready_go", "authority");
      const { core } = await renderApp({ world, now, path: POLISH });
      await core.transport("release_bid", { tenderId: ids.tender });
      await userEvent
        .setup({ advanceTimers: vi.advanceTimersByTime })
        .click(screen.getByRole("button", { name: "Sync Work Pack" }));
      expect(await screen.findByRole("button", { name: "Save the bid pack…" })).toBeTruthy();

      world.desk.tender.status = "open";
      const answer = world.desk.release?.sections.find((s) => s.department === "hse");
      if (!answer) throw new Error("fixture changed");
      answer.review = "corrected";
      await vi.advanceTimersByTimeAsync(31_000);
      expect(await screen.findByText(/Round 1 was sent back by HSE/)).toBeTruthy();
      expect(screen.queryByRole("button", { name: "Save the bid pack…" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("an_16_displays_advisory_automation_hygiene_banner_for_rapid_accepts_and_high_overrides", async () => {
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    world.finalPolish.automation_hygiene = {
      rapid_accept_count: 4,
      max_rapid_accept_streak: 4,
      median_review_ms: 900,
      override_count: 3,
      live_requirement_count: 10,
      override_ratio_bp: 3000,
      rapid_accept_warning: true,
      high_override_warning: true,
    };
    await renderApp({ world, now, path: POLISH });
    const hygiene = await screen.findByRole("region", { name: /Signs of a hurried review/ });
    expect(hygiene.textContent).toContain("4 suggestions in a row were accepted in under 2 seconds each");
    expect(hygiene.textContent).toContain("30.0%");
    await expectNoAxeViolations();
  });

  it("c_13_c_09_authority_generates_online_replacement_draft_and_queues_it_as_external_suggestion", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.modeB = {
      readiness: "ready",
      mode_a_lock: false,
      provider_name: "Zero-Retention Cloud",
      base_url: "https://api.zero-retention.example/v1",
      model: "gpt-4o-mini",
      contract_verified: true,
      contract_verified_at: Date.parse("2027-02-20T09:00:00Z"),
      has_api_key: true,
      external_send_count: 0,
    };
    await renderApp({ world, path: POLISH });
    const assistant = await screen.findByRole("region", { name: /Draft online/ });
    await user.selectOptions(within(assistant).getByLabelText("Why draft online"), "outdated_local");
    await user.type(
      within(assistant).getByLabelText(/What the draft should cover/),
      "Replace outdated 2022 HSE policy narrative with current structure",
    );
    await user.click(within(assistant).getByRole("button", { name: "Show what would be sent" }));
    await user.click(await within(assistant).findByLabelText(/I read the text above/));
    await user.click(within(assistant).getByRole("button", { name: "Send it and get a draft" }));

    expect(await within(assistant).findByText(/Added to Final Polish as an external suggestion/)).toBeTruthy();
    await waitFor(() => expect(screen.getByText("Decided 1 of 7")).toBeTruthy());
  });

  it("shows_a_long_queue_a_part_at_a_time_and_follows_the_keyboard_past_it", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [model] = world.finalPolish.suggestions;
    if (!model) throw new Error("fixture changed");
    for (let n = 1; n <= 40; n += 1) {
      world.finalPolish.suggestions.push({
        ...structuredClone(model),
        suggestion_id: `01900000-0000-7000-8000-ffff${n.toString(16).padStart(8, "0")}`,
      });
    }
    await renderApp({ path: POLISH, world });
    const queue = await screen.findByRole("region", { name: "Suggestions to decide" });
    const rows = () => within(queue).getAllByRole("listitem").length;
    expect(rows()).toBe(25);
    await user.keyboard("j".repeat(30));
    expect(rows()).toBeGreaterThan(25);
    expect(queue.querySelector("[aria-current=true]")).toBeTruthy();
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
