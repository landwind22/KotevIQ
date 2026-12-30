import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ids, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { polishReply } from "../../bindings/sample-trace";
import { answer, expectNoAxeViolations, renderApp } from "../../test/render";

const POLISH = `/tenders/${ids.tender}/final-polish`;
const reasonField = () => screen.getByLabelText("Reason for your decision");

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

  it("uc_08_a_text_goes_into_the_bid_only_with_a_reason", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: POLISH });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    const decisions = () => core.calls.filter((call) => call.command === "decide_suggestion");
    await user.keyboard("a");
    expect(document.activeElement).toBe(reasonField());
    expect(reasonField().getAttribute("aria-invalid")).toBe("true");
    expect(inspector.getByText("Say why this text goes into the bid, then accept it.")).toBeTruthy();
    await user.type(reasonField(), "   ");
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    expect(decisions()).toHaveLength(0);

    // Another suggestion has a reason of its own, and what was typed for this one is still there afterwards.
    await user.type(reasonField(), "The draft leaves{enter}the interval open");
    expect(inspector.queryByText("Say why this text goes into the bid, then accept it.")).toBeNull();
    const queue = within(screen.getByRole("region", { name: "Suggestions to decide" }));
    await user.click(queue.getByRole("button", { name: /Mainline Welding Inspection/ }));
    expect(reasonField()).toHaveProperty("value", "");
    await user.click(queue.getByRole("button", { name: /Route Survey/ }));
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    expect(await inspector.findByText("Reason: The draft leaves the interval open")).toBeTruthy();
    expect(decisions().map((call) => call.args?.reason)).toEqual(["The draft leaves the interval open"]);
  });

  it("c_10_a_held_key_decides_one_suggestion_and_not_the_ones_after_it", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: POLISH });
    await screen.findByRole("region", { name: "Review this suggestion" });
    await user.type(reasonField(), "It names the interval");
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

    // J advances to next suggestion, K goes back, R rejects without a reason.
    await user.keyboard("j");
    expect(inspector.textContent).toContain("Mainline Welding Inspection and Test Plan");
    await user.keyboard("k");
    expect(inspector.textContent).toContain("Route Survey & Geotechnical Investigation");
    await user.keyboard("r");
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

  it("uc_10_a_text_without_a_reason_holds_the_release_until_it_is_accepted_with_one", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const accepted = world.finalPolish.suggestions.find((s) => s.state === "accepted");
    if (!accepted?.decided) throw new Error("fixture changed");
    accepted.decided.reason = null;
    const { core } = await renderApp({ world, now, path: POLISH });
    await expect(core.transport("release_bid", { tenderId: ids.tender })).rejects.toMatchObject({ code: "refused" });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }));
    const notice = `The accepted text for clause ${accepted.clause_ref} has no reason`;
    expect(release.getByText(new RegExp(notice))).toBeTruthy();
    const button = () => release.getByRole("button", { name: "Approve & Release bid" });
    expect(button().hasAttribute("disabled")).toBe(true);
    await expectNoAxeViolations();

    await user.click(screen.getByRole("button", { name: new RegExp(accepted.anchor) }));
    await user.click(await screen.findByRole("button", { name: "Take back the decision" }));
    await waitFor(() => expect(button().hasAttribute("disabled")).toBe(false));
    expect(release.queryByText(new RegExp(notice))).toBeNull();
  });

  it.each([
    ["invalid", /too long to send together/],
    ["refused", /something in the bid changed meanwhile/],
    ["denied", /check that this PC has free disk space/],
  ])("uc_10_a_release_that_the_core_refuses_as_%s_says_what_to_do_and_reads_the_bid_again", async (code, says) => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const { core, history } = await renderApp({
      path: POLISH,
      world,
      now,
      around: (transport) => (command, args) =>
        command === "release_bid" ? Promise.reject({ code, message: "" }) : transport(command, args),
    });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }));
    const reads = () => core.calls.filter((call) => call.command === "final_polish").length;
    const before = reads();
    await user.click(release.getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    expect(await release.findByText(says)).toBeTruthy();
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
    expect(history.location.pathname).toBe(POLISH);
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

  it("uc_08_a_slow_read_from_before_a_decision_does_not_undo_it_on_the_screen", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let isSlow = false;
      let arrive: () => void = () => undefined;
      const late = new Promise<void>((resolve) => {
        arrive = resolve;
      });
      await renderApp({
        path: POLISH,
        around: (transport) => async (command, args) => {
          const reply = structuredClone(await transport(command, args));
          if (command === "final_polish" && isSlow) await late;
          return reply;
        },
      });
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      await user.type(await screen.findByLabelText("Reason for your decision"), "It answers the clause");
      isSlow = true;
      await vi.advanceTimersByTimeAsync(31_000);
      await user.click(screen.getByRole("button", { name: "Accept insertion" }));
      expect(await screen.findByRole("button", { name: "Take back the decision" })).toBeTruthy();
      arrive();
      await vi.advanceTimersByTimeAsync(1_000);
      expect(screen.getByRole("button", { name: "Take back the decision" })).toBeTruthy();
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

  const askFor = async (user: ReturnType<typeof userEvent.setup>, reqId: string) => {
    const panel = within(await screen.findByRole("region", { name: "Ask for a suggestion" }));
    await user.selectOptions(panel.getByLabelText("Requirement"), reqId);
    await user.click(panel.getByRole("button", { name: "Draft a suggestion" }));
    return panel;
  };

  it("uc_08_the_authority_asks_for_a_suggestion_reads_its_passage_and_takes_a_decision_back", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const panel = await askFor(user, ids.req.hsePlan);
    expect(await panel.findByText(/a suggestion is ready\. Check its source/)).toBeTruthy();
    expect(panel.queryByRole("option", { name: /6\.2\.3/ })).toBeNull();

    await user.click(panel.getByRole("button", { name: "Show the suggestion" }));
    expect(panel.queryByRole("button", { name: "Show the suggestion" })).toBeNull();
    expect(document.querySelector("main")?.contains(document.activeElement)).toBe(true);
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("HSE plan, Escravos spur line 2025.pdf")).toBeTruthy();
    expect(inspector.getByText(/Approved for use in bids/)).toBeTruthy();
    expect(inspector.getByText(/the clients listed on the Organisation screen/)).toBeTruthy();
    expect(inspector.queryByRole("button", { name: "Take back the decision" })).toBeNull();

    await user.type(reasonField(), "The draft holds no HSE plan");
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    await user.click(await inspector.findByRole("button", { name: "Take back the decision" }));
    await waitFor(() =>
      expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", false),
    );
    expect(inspector.queryByRole("button", { name: "Take back the decision" })).toBeNull();
    expect(document.querySelector("main")?.contains(document.activeElement)).toBe(true);
    await expectNoAxeViolations();
  });

  it("c_10_a_draft_that_arrives_does_not_take_the_place_of_the_suggestion_on_show", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const onShow = world.finalPolish.suggestions[0]?.suggestion_id;
    const { core } = await renderApp({ path: POLISH, world });
    const panel = await askFor(user, ids.req.hsePlan);
    expect(await panel.findByRole("button", { name: "Show the suggestion" })).toBeTruthy();
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText(/^Section 7\.1/)).toBeTruthy();
    fireEvent.keyDown(window, { key: "r" });
    await waitFor(() => expect(screen.getByText("Decided 2 of 7")).toBeTruthy());
    const decided = core.calls.filter((call) => call.command === "decide_suggestion");
    expect(decided.map((call) => call.args?.suggestionId)).toEqual([onShow]);
  });

  it("uc_08_nothing_is_decided_while_the_bid_is_released", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const { core } = await renderApp({
      path: POLISH,
      world,
      now,
      around: (transport) => (command, args) =>
        command === "release_bid" ? new Promise(() => undefined) : transport(command, args),
    });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    await user.click(screen.getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    const buttons = () =>
      ["Accept insertion", "Reject insertion", "Take back the decision"].flatMap((name) =>
        inspector.queryAllByRole("button", { name }),
      );
    await waitFor(() => expect(buttons().every((button) => button.hasAttribute("disabled"))).toBe(true));
    expect(buttons().length).toBeGreaterThan(1);
    fireEvent.keyDown(window, { key: "r" });
    expect(core.calls.some((call) => call.command === "decide_suggestion")).toBe(false);
  });

  it("uc_08_a_text_for_a_replaced_clause_is_marked_and_leaves_nothing_to_decide", async () => {
    const world = sampleWorld();
    const [first] = world.finalPolish.suggestions;
    if (first) first.state = "clause_replaced";
    await renderApp({ path: POLISH, world });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Clause not in the bid")).toBeTruthy();
    expect(inspector.getByText(/nothing is left to decide/)).toBeTruthy();
    expect(inspector.queryByRole("button", { name: "Accept insertion" })).toBeNull();
    expect(screen.getByText("Decided 1 of 5")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_106_a_suggestion_from_a_file_of_others_cannot_be_accepted", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [first] = world.finalPolish.suggestions;
    if (first) first.state = "source_not_ours";
    for (const source of first?.sources ?? []) source.ownership = "not_ours";
    const { core } = await renderApp({ path: POLISH, world });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Source not ours")).toBeTruthy();
    expect(inspector.getByText("Not ours")).toBeTruthy();
    expect(inspector.getByText(/its source is a tender document or does not name your organisation/)).toBeTruthy();
    expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
    fireEvent.keyDown(window, { key: "a" });
    expect(core.calls.some((call) => call.command === "decide_suggestion")).toBe(false);
    await expectNoAxeViolations();

    await user.selectOptions(screen.getByLabelText("Queue filter"), "Failed checks / blocked");
    expect(inspector.getByText("Source not ours")).toBeTruthy();
    await user.click(inspector.getByRole("button", { name: "Reject insertion" }));
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());
  });

  it("fr_106_a_suggestion_whose_source_is_gone_can_only_be_rejected", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [first] = world.finalPolish.suggestions;
    if (first) first.state = "source_gone";
    for (const source of first?.sources ?? []) source.ownership = "unknown";
    await renderApp({ path: POLISH, world });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Source changed or removed")).toBeTruthy();
    expect(inspector.getByText(/cannot tell whose document it was/)).toBeTruthy();
    expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
    await expectNoAxeViolations();
    await user.selectOptions(screen.getByLabelText("Queue filter"), "Failed checks / blocked");
    await user.click(inspector.getByRole("button", { name: "Reject insertion" }));
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());
  });

  it("fr_16_a_suggestion_whose_source_is_held_back_since_the_draft_can_only_be_rejected", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [first] = world.finalPolish.suggestions;
    if (first) first.state = "source_held_back";
    const { core } = await renderApp({ path: POLISH, world });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Source held back")).toBeTruthy();
    expect(inspector.getByText(/holds the file of its source back since the draft/)).toBeTruthy();
    expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
    fireEvent.keyDown(window, { key: "a" });
    expect(core.calls.some((call) => call.command === "decide_suggestion")).toBe(false);
    await expectNoAxeViolations();
    await user.selectOptions(screen.getByLabelText("Queue filter"), "Failed checks / blocked");
    await user.click(inspector.getByRole("button", { name: "Reject insertion" }));
    await waitFor(() => expect(screen.getByText("Decided 2 of 6")).toBeTruthy());
  });

  it("fr_16_a_text_that_names_a_client_entered_since_holds_the_release_whatever_was_allowed", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const accepted = world.finalPolish.suggestions.find((s) => s.state === "accepted");
    if (!accepted) throw new Error("fixture changed");
    accepted.text += " As for Okpai Power.";
    const { core } = await renderApp({ world, now, path: POLISH });
    const enter = (clients: string[]) =>
      core.transport("set_organisation_names", { names: world.organisationNames, clients });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }));
    const button = () => release.getByRole("button", { name: "Approve & Release bid" });
    // The buyer of this tender is Delta Gas Transmission, and "place" says nothing about Ace.
    accepted.text += " The place is Delta Gas territory.";
    await enter(["Delta Gas", "Ace"]);
    expect(accepted.lost_proof).toBeNull();
    await enter(["Delta Gas", "Ace", "Okpai"]);
    await expect(core.transport("release_bid", { tenderId: ids.tender })).rejects.toMatchObject({ code: "held_back" });

    await user.click(button());
    await user.click(await screen.findByRole("button", { name: "Release the bid" }));
    expect(await release.findByText(/because it names another client or KotevIQ holds its source back/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: new RegExp(accepted.anchor) }));
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Names another client")).toBeTruthy();
    expect(inspector.getByText(/did not know when you accepted this text/)).toBeTruthy();
    expect(inspector.getByText("Confidentiality").parentElement?.textContent).toContain("Failed");
    await expectNoAxeViolations();
    await user.click(inspector.getByRole("button", { name: "Take back the decision" }));
    expect(await inspector.findByText(/did not know when it drafted the text/)).toBeTruthy();
    expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
    await waitFor(() => expect(button().hasAttribute("disabled")).toBe(false));
  });

  it("fr_16_a_text_whose_source_is_held_back_since_the_decision_holds_the_release", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const accepted = world.finalPolish.suggestions.find((s) => s.state === "accepted");
    const [source] = accepted?.sources ?? [];
    if (!accepted || !source) throw new Error("fixture changed");
    const [hit] = world.heritageCorpus.hse;
    if (!hit) throw new Error("fixture changed");
    source.passage = hit.excerpt;
    world.contentOf = { [accepted.suggestion_id]: hit.content_hash };
    const { core } = await renderApp({ world, now, path: POLISH });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }));
    const button = () => release.getByRole("button", { name: "Approve & Release bid" });
    expect(button().hasAttribute("disabled")).toBe(false);

    hit.flags = ["confidential"];
    await core.transport("allow_reuse", {
      contentHash: hit.content_hash,
      isAllowed: false,
      flags: [],
      clients: [],
    });
    await expect(core.transport("release_bid", { tenderId: ids.tender })).rejects.toMatchObject({ code: "held_back" });
    await user.click(button());
    await user.click(await screen.findByRole("button", { name: "Release the bid" }));
    const notice = new RegExp(`cannot be released with the accepted text for clause ${accepted.clause_ref}`);
    expect(await release.findByText(notice)).toBeTruthy();
    expect(release.getByText(/something in the bid changed meanwhile/)).toBeTruthy();
    expect(button().hasAttribute("disabled")).toBe(true);

    await user.click(screen.getByRole("button", { name: new RegExp(accepted.anchor) }));
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Source held back")).toBeTruthy();
    expect(inspector.getByText(/since you accepted this text/)).toBeTruthy();
    await expectNoAxeViolations();
    await user.click(inspector.getByRole("button", { name: "Take back the decision" }));
    await waitFor(() => expect(button().hasAttribute("disabled")).toBe(false));
    expect(release.queryByText(notice)).toBeNull();
  });

  it("fr_106_asks_for_the_names_of_the_organisation_and_says_which_file_was_left_out", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.finalPolish.organisation_named = false;
    await renderApp({
      path: POLISH,
      world,
      around: (transport) => async (command, args) =>
        command === "draft_suggestion"
          ? {
              polish: polishReply(world),
              outcome: {
                result: "gap",
                reason: "only_files_of_others",
                findings: [],
              },
              left_out: ["partner-iso.pdf"],
              held_back: [],
              held_offers: [],
            }
          : transport(command, args),
    });
    const panel = await askFor(user, ids.req.hsePlan);
    expect(panel.getByText(/it may draft from the file of a partner or a client/)).toBeTruthy();
    expect(await panel.findByText(/the files that fit do not name your organisation/)).toBeTruthy();
    expect(panel.getByText("Left out, because they do not name your organisation:")).toBeTruthy();
    expect(panel.getByText("partner-iso.pdf")).toBeTruthy();
    await user.click(panel.getByRole("link", { name: "Enter the names of your organisation" }));
    expect(await screen.findByRole("region", { name: "Names of your organisation" })).toBeTruthy();
  });

  it("fr_106_says_which_file_was_left_out_beside_a_suggestion_too", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: POLISH,
      around: (transport) => async (command, args) => {
        const reply = await transport(command, args);
        return command === "draft_suggestion" ? { ...(reply as object), left_out: ["letterless-iso.pdf"] } : reply;
      },
    });
    const panel = await askFor(user, ids.req.hsePlan);
    expect(await panel.findByRole("button", { name: "Show the suggestion" })).toBeTruthy();
    expect(panel.getByText("letterless-iso.pdf")).toBeTruthy();
  });

  it("fr_16_names_the_file_that_is_held_back_and_says_where_to_allow_it", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({
      path: POLISH,
      world,
      around: (transport) => async (command, args) =>
        command === "draft_suggestion"
          ? {
              polish: polishReply(world),
              outcome: { result: "gap", reason: "only_held_files", findings: [] },
              left_out: [],
              held_back: ["team-passports.pdf"],
              held_offers: ["references.pdf"],
            }
          : transport(command, args),
    });
    const panel = await askFor(user, ids.req.hsePlan);
    expect(
      await panel.findByText(/Find them with Search past bids under Operations, read them, and allow/),
    ).toBeTruthy();
    expect(panel.getByText("Held back until somebody on this PC allows them:")).toBeTruthy();
    expect(panel.getByText("team-passports.pdf")).toBeTruthy();
    expect(panel.getByText(/^Offered passages that name another client/)).toBeTruthy();
    expect(panel.getByText("references.pdf")).toBeTruthy();
    expect(panel.queryByText(/^Left out/)).toBeNull();
  });

  it("uc_08_a_wipe_of_the_index_takes_the_passages_off_the_screen", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const panel = await askFor(user, ids.req.hsePlan);
    await user.click(await panel.findByRole("button", { name: "Show the suggestion" }));
    expect(screen.getByText(/Approved for use in bids/)).toBeTruthy();
    expect(screen.getByText(/This document names your organisation/)).toBeTruthy();
    await user.click(screen.getByText("Wipe this PC's index of past bids"));
    await user.type(screen.getByLabelText("Type WIPE to confirm"), "WIPE");
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    expect((await screen.findAllByText("KotevIQ no longer has the text of this source.")).length).toBeGreaterThan(0);
    expect(screen.getByText(/KotevIQ cannot tell whose document this is/)).toBeTruthy();
    expect(screen.queryByText(/Approved for use in bids/)).toBeNull();
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText("Source changed or removed")).toBeTruthy();
    expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", true);
  });

  it("uc_08_says_why_nothing_was_drafted_and_what_the_discarded_text_got_wrong", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.finalPolish.suggestions = [];
    await renderApp({ path: POLISH, world });
    expect(await screen.findByText("There are no suggestions yet.")).toBeTruthy();
    const panel = await askFor(user, ids.req.ltiStats);
    expect(await panel.findByText(/the text failed a check and was discarded/)).toBeTruthy();
    expect(panel.getByText(/“Annual HSE statistics 2021” has expired/)).toBeTruthy();
    await askFor(user, ids.req.wpsPqr);
    expect(await panel.findByText(/nothing in your files fits\. Under Operations/)).toBeTruthy();
    expect(panel.queryByText(/Annual HSE statistics/)).toBeNull();
    await expectNoAxeViolations();
  });

  it("uc_08_a_draft_goes_on_while_the_authority_works_on_another_screen", async () => {
    const user = userEvent.setup();
    let finish: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      finish = resolve;
    });
    const { core } = await renderApp({
      path: POLISH,
      around: (transport) => async (command, args) => {
        if (command === "draft_suggestion") await held;
        return transport(command, args);
      },
    });
    await askFor(user, ids.req.hsePlan);
    await user.click(screen.getByRole("link", { name: "Operations" }));
    await screen.findByRole("heading", { level: 1, name: "Operations" });
    await user.click(screen.getByRole("link", { name: "Final Polish" }));
    const panel = within(await screen.findByRole("region", { name: "Ask for a suggestion" }));
    expect(panel.getByText(/the AI is drafting/)).toBeTruthy();
    expect(panel.getByRole("button", { name: "Draft a suggestion" })).toHaveProperty("disabled", true);
    finish();
    expect(await panel.findByText(/a suggestion is ready/)).toBeTruthy();
    expect(screen.getByText("Decided 1 of 7")).toBeTruthy();
    expect(core.calls.filter((call) => call.command === "draft_suggestion")).toHaveLength(1);
  });

  it("uc_08_says_that_the_ai_on_this_pc_is_not_running_and_looks_again", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.finalPolish.local_ai = false;
    world.finalPolish.unread_drafts = ["hse", "finance"];
    await renderApp({ path: POLISH, world });
    const panel = within(await screen.findByRole("region", { name: "Ask for a suggestion" }));
    expect(panel.getByText(/The AI on this PC is not running/)).toBeTruthy();
    expect(panel.queryByRole("button", { name: "Draft a suggestion" })).toBeNull();
    expect(screen.getByText(/cannot read the drafts of HSE and Finance/)).toBeTruthy();
    world.finalPolish.local_ai = true;
    await user.click(panel.getByRole("button", { name: "Check again" }));
    expect(await panel.findByRole("button", { name: "Draft a suggestion" })).toBeTruthy();
  });

  it("uc_08_a_released_bid_offers_no_decision_that_it_would_not_hold", async () => {
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    world.finalPolish.tender_status = "approved";
    const { core } = await renderApp({ world, now, path: POLISH });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    expect(inspector.getByText(/its suggestions can no longer change/)).toBeTruthy();
    for (const name of ["Accept insertion", "Reject insertion", "Take back the decision"]) {
      expect(inspector.queryByRole("button", { name })).toBeNull();
    }
    expect(screen.queryByRole("region", { name: "Ask for a suggestion" })).toBeNull();
    fireEvent.keyDown(window, { key: "r" });
    expect(core.calls.some((call) => call.command === "decide_suggestion")).toBe(false);
  });

  it("uc_08_says_that_a_decision_was_not_saved", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: POLISH,
      around: (transport) => async (command, args) => {
        if (command === "decide_suggestion") throw { code: "unavailable" };
        return transport(command, args);
      },
    });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }));
    await user.type(reasonField(), "It names the interval");
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    expect(await inspector.findByText("Your decision was not saved. Try again.")).toBeTruthy();
    expect(reasonField()).toHaveProperty("value", "It names the interval");
    await user.keyboard("j");
    expect(inspector.queryByText("Your decision was not saved. Try again.")).toBeNull();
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
