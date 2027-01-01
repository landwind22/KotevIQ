import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import authorityDesk from "../../bindings/fixtures/authority_desk.json";
import authorityDeskReleased from "../../bindings/fixtures/authority_desk_released.json";
import { countingOf } from "../../bindings/gates";
import {
  ids,
  leadWorld,
  type MemoryWorld,
  memoryCore,
  recomputeWorldReadiness,
  sampleWorld,
} from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { AuthorityDesk, CRITICAL_WEIGHT, ReqId, TenderId } from "../../bindings/schema";
import { pointsOf } from "../../shared/counting";
import { formatWeight } from "../../shared/i18n/format";
import { openItems } from "../../shared/missing-items";
import { expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const READINESS = `/tenders/${ids.tender}/readiness`;
const POLISH = `/tenders/${ids.tender}/final-polish`;
const DESK = `/tenders/${ids.tender}/desk`;
const tenderId = TenderId.parse(ids.tender);
const LTI = "State lost-time injury statistics for the last five years.";
const ISO_45001 = "The bidder shall hold a valid ISO 45001 certificate.";

const panel = () => screen.findByRole("region", { name: "How the score is worked out" });

function requirement(world: MemoryWorld, quote: string) {
  const found = world.desk.requirements.find((r) => r.quote === quote);
  if (!found) throw new Error(`no requirement says: ${quote}`);
  return found;
}

function bidManagerWorld(): MemoryWorld {
  const world = sampleWorld();
  world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
  return world;
}

/** Every gate is closed, so only the score and the critical requirements decide. */
function closedGates(): MemoryWorld {
  const world = sampleWorld();
  for (const req of world.desk.requirements.filter((q) => q.pass_fail)) {
    req.status = "met";
    req.override_reason = "Seen on file";
  }
  recomputeWorldReadiness(world);
  return world;
}

describe("How the score is worked out", () => {
  it.each([
    ["authority_desk", authorityDesk],
    ["authority_desk_released", authorityDeskReleased],
  ])("fr_42_the_lines_of_%s_add_up_to_the_scores_of_the_core", (_, reply) => {
    const { readiness } = AuthorityDesk.parse(reply);
    const lines = readiness.sections.flatMap((s) => s.lines);
    const scoreOf = (some: typeof lines) => {
      const { earned, possible } = pointsOf(some);
      return possible === 0 ? null : Math.floor((earned * 10_000) / possible);
    };
    expect(lines.length).toBeGreaterThan(0);
    expect(scoreOf(lines)).toBe(readiness.score?.basis_points ?? null);
    expect(scoreOf(lines.filter((l) => !l.is_gate))).toBe(readiness.others_basis_points);
    for (const section of readiness.sections) {
      expect(scoreOf(section.lines)).toBe(section.score?.basis_points ?? null);
    }
  });

  it("fr_42_shows_the_sum_behind_the_score_and_the_share_of_each_answer", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ path: READINESS, world });
    const { readiness } = world.desk;
    const { earned, possible } = pointsOf(readiness.sections.flatMap((s) => s.lines).filter((l) => !l.is_gate));
    expect(Math.floor((earned * 10_000) / possible)).toBe(readiness.others_basis_points);
    expect((await panel()).textContent).toContain(
      `The requirements that are not gates reach ${formatWeight(earned, "en")} of ${formatWeight(possible, "en")} points. That is 83%.`,
    );
    const table = within((await openTask(user, "How one requirement counts")).getByRole("table"));
    expect(
      table
        .getAllByRole("row")
        .slice(1)
        .map((row) => row.lastElementChild?.textContent),
    ).toEqual(["1", "0.5", "0.5", "0.25", "0"]);
  });

  it("fr_42_the_authority_leaves_a_requirement_out_and_the_list_keeps_who_and_why", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const { core } = await renderApp({ path: READINESS, world });
    const before = world.desk.readiness.counts.not_applicable;
    const form = await openTask(user, "Change how a requirement counts");
    await user.selectOptions(
      form.getByLabelText("Requirement"),
      form.getByRole<HTMLOptionElement>("option", { name: /lost-time injury/ }),
    );
    await user.selectOptions(form.getByLabelText("Is it part of this bid?"), "No, it does not apply");
    await user.type(form.getByLabelText("Your reason"), "The buyer took clause 6.3.2 out");
    await user.click(form.getByRole("button", { name: "Save how it counts" }));

    const list = await within(await panel()).findByRole("table", { name: /count in another way/ });
    expect(list.textContent).toContain("Does not apply");
    expect(list.textContent).toContain("The buyer took clause 6.3.2 out");
    expect(core.calls.filter((call) => call.command === "rule_on_counting")).toHaveLength(1);
    expect(requirement(world, LTI).counting_ruling?.counting.applies).toBe(false);
    expect(world.desk.readiness.counts.not_applicable).toBe(before + 1);
    expect(form.getByLabelText<HTMLTextAreaElement>("Your reason").value).toBe("");
  });

  it("fr_41_the_bid_manager_cannot_leave_a_gate_out_or_take_its_document_away", async () => {
    const user = userEvent.setup();
    const world = bidManagerWorld();
    requirement(world, LTI).counting_ruling = {
      counting: { importance: "normal", needs_document: false, applies: true },
      reason: "A statement is enough",
      ruled_by: ids.key.authority,
      by_authority: true,
      importance_only: false,
      ruled_at: 1,
    };
    recomputeWorldReadiness(world);
    await renderApp({ path: READINESS, world });
    const form = await openTask(user, "Change how a requirement counts");
    expect(form.queryByRole("option", { name: /lost-time injury/ })).toBeNull();
    const settled = world.desk.requirements.find((r) => r.override_reason !== null && r.superseded === null);
    const offered = form.getAllByRole("option").map((option) => option.textContent);
    expect(settled).toBeDefined();
    expect(offered.some((text) => text?.includes(settled?.quote.slice(0, 30) ?? ""))).toBe(false);
    await user.selectOptions(
      form.getByLabelText("Requirement"),
      form.getByRole<HTMLOptionElement>("option", { name: /ISO 45001/ }),
    );
    expect(form.getByLabelText("How important is it?")).toHaveProperty("disabled", false);
    expect(form.getByLabelText("Does it need a document?")).toHaveProperty("disabled", true);
    expect(form.getByLabelText("Is it part of this bid?")).toHaveProperty("disabled", true);
    expect(form.getAllByText("This is a mandatory gate, so only the Authority can change this.")).toHaveLength(2);
  });

  it("c_10_the_authority_leaves_a_gate_out_and_the_register_does_not_call_it_closed", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ path: READINESS, world });
    const register = await screen.findByRole("region", { name: "Mandatory gates" });
    const row = () => within(register).getByText(ISO_45001).closest("tr");
    expect(row()?.textContent).toContain("Open");
    const form = await openTask(user, "Change how a requirement counts");
    await user.selectOptions(
      form.getByLabelText("Requirement"),
      form.getByRole<HTMLOptionElement>("option", { name: /ISO 45001/ }),
    );
    await user.selectOptions(form.getByLabelText("Is it part of this bid?"), "No, it does not apply");
    await user.type(form.getByLabelText("Your reason"), "Lot 2 only");
    await user.click(form.getByRole("button", { name: "Save how it counts" }));
    await waitFor(() => expect(row()?.textContent).toContain("Does not apply"));
    expect(row()?.textContent).not.toContain("Closed");
    // Nobody has to find a document for it any more.
    const { missing_items, requirements } = await createApi(memoryCore(world).transport).authorityDesk({ tenderId });
    const items = openItems({ missing_items, requirements }).map((item) => item.req_id);
    expect(missing_items.some((item) => item.req_id === ids.req.iso45001)).toBe(true);
    expect(items).not.toContain(ids.req.iso45001);
  });

  it("fr_40_nobody_is_asked_for_a_clause_that_does_not_apply", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const reqId = ReqId.parse(ids.req.iso45001);
    const leftOut = { importance: "important", needs_document: true, applies: false } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting: leftOut, reason: "Lot 2 only" });
    world.session = leadWorld().session;
    const { unmount } = await renderApp({ world });
    const mine = within(await screen.findByRole("region", { name: "Your requirements" }));
    expect(mine.getByText(/^How it counts: Does not apply/).textContent).toContain("Lot 2 only");
    expect(mine.queryByText("Renewed ISO 45001 certificate")).toBeNull();
    const row = within(mine.getByText(ISO_45001).closest("li") ?? document.body);
    expect(row.getByRole("button", { name: "Update status" })).toBeTruthy();
    expect(row.queryByRole("button", { name: "Log missing item" })).toBeNull();
    expect(mine.getByText("Signed LTI statistics for 2022 to 2026")).toBeTruthy();
    unmount();

    // The Bid Manager cannot bring it back as a gate, so the form does not offer it.
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    const gate = requirement(world, ISO_45001);
    gate.pass_fail = false;
    await renderApp({ path: READINESS, world });
    const register = await openTask(userEvent.setup(), "Make a requirement a gate");
    expect(register.queryByRole("option", { name: /ISO 45001/ })).toBeNull();
    expect(register.getByRole("option", { name: /lost-time injury/ })).toBeTruthy();
  });

  it("uc_08_no_text_of_a_clause_that_does_not_apply_goes_into_the_bid", async () => {
    const world = closedGates();
    const api = createApi(memoryCore(world).transport);
    const accepted = world.finalPolish.suggestions.filter((item) => item.state === "accepted");
    const reqId = ReqId.parse(accepted[0]?.req_id);
    const leftOut = { importance: "normal", needs_document: true, applies: false } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting: leftOut, reason: "Lot 2 only" });
    const stateOf = (reply: Awaited<ReturnType<typeof api.finalPolish>>) =>
      reply.suggestions.filter((item) => item.req_id === reqId).map((item) => item.state);
    expect(new Set(stateOf(await api.finalPolish({ tenderId })))).toEqual(new Set(["clause_replaced"]));
    await expect(api.draftSuggestion({ tenderId, reqId })).rejects.toMatchObject({ code: "not_found" });
    await api.setBidRules({ tenderId, rule: "others", leastBp: 8_000, components: [] });
    expect(new Set(stateOf(await api.releaseBid({ tenderId })))).toEqual(new Set(["clause_replaced"]));
  });

  it("c_10_a_gate_that_the_authority_eased_stays_eased_until_it_turns_into_a_gate_again", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const reqId = ReqId.parse(requirement(world, LTI).req_id);
    const list = (components: string[]) => api.setBidRules({ tenderId, rule: "others", leastBp: 8_000, components });
    const noDocument = { importance: "normal", needs_document: false, applies: true } as const;
    const needsDocument = () => countingOf(requirement(world, LTI)).needs_document;
    await list(["Injury statistics"]);
    await api.ruleOnCounting({ tenderId, reqId, counting: noDocument, reason: "A statement is enough" });
    await list(["Injury statistics", "Bid bond"]);
    expect(needsDocument()).toBe(false);
    await list([]);
    await list(["Injury statistics"]);
    expect(needsDocument()).toBe(true);
  });

  it("c_10_what_was_said_before_a_clause_became_a_gate_is_marked_as_over", async () => {
    const world = bidManagerWorld();
    const api = createApi(memoryCore(world).transport);
    const reqId = ReqId.parse(requirement(world, LTI).req_id);
    const counting = { importance: "important", needs_document: true, applies: false } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting, reason: "Lot 2 only" });
    world.session = sampleWorld().session;
    await api.setBidRules({ tenderId, rule: "others", leastBp: 8_000, components: ["Injury statistics"] });
    await renderApp({ path: READINESS, world });
    const row = within(await panel())
      .getByText(LTI)
      .closest("tr");
    expect(row?.textContent).toContain("Important, needs a document");
    expect(row?.textContent).toContain("only the importance still stands");
    expect(row?.textContent).toContain("Lot 2 only");
  });

  it("c_10_the_bid_manager_makes_no_gate_of_what_the_authority_freed_of_its_document", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const reqId = ReqId.parse(requirement(world, LTI).req_id);
    const counting = { importance: "normal", needs_document: false, applies: true } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting, reason: "A statement is enough" });
    world.session = bidManagerWorld().session;
    const gate = api.ruleOnGate({ tenderId, reqId, isGate: true, reason: "Clause 6.3.2" });
    await expect(gate).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("c_10_a_format_rule_can_become_a_gate_after_the_authority_changed_its_importance", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const clause = requirement(world, LTI);
    clause.kind = "format_rule";
    const reqId = ReqId.parse(clause.req_id);
    const asRead = { importance: "important", needs_document: false, applies: true } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting: asRead, reason: "The buyer insists" });
    world.session = bidManagerWorld().session;
    await api.ruleOnGate({ tenderId, reqId, isGate: true, reason: "Clause 6.3.2" });
    expect(countingOf(clause).needs_document).toBe(true);
    world.session = sampleWorld().session;
    await api.ruleOnGate({ tenderId, reqId, isGate: false, reason: "The buyer waived it" });
    expect(countingOf(clause)).toEqual(asRead);
  });

  it("c_10_corrected_words_keep_what_the_authority_said_of_the_importance", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const reqId = ReqId.parse(requirement(world, LTI).req_id);
    const critical = { importance: "critical", needs_document: false, applies: true } as const;
    await api.ruleOnCounting({ tenderId, reqId, counting: critical, reason: "Safety first" });
    const flagged = await api.raiseDoubt({ tenderId, reqId, acceptedAt: null, kind: "wrong_words", note: "Page 23" });
    const doubtId = flagged.doubts.at(-1)?.doubt_id;
    if (!doubtId) throw new Error("no flag was raised");
    const quote = "State lost-time injury statistics for the last seven years.";
    await api.settleDoubt({ tenderId, doubtId, outcome: "corrected", quote, binding: "required", reason: "Page 23" });
    const corrected = requirement(world, quote);
    expect(corrected.weight).toBe(CRITICAL_WEIGHT);
    expect(corrected.counting_ruling).toMatchObject({ by_authority: true, counting: { needs_document: true } });

    world.session = { ...world.session, key_id: ids.key.bidManager, role: "bid_manager" };
    const lighter = { importance: "normal", needs_document: true, applies: true } as const;
    const refused = api.ruleOnCounting({
      tenderId,
      reqId: ReqId.parse(corrected.req_id),
      counting: lighter,
      reason: "It is a small one",
    });
    await expect(refused).rejects.toMatchObject({ code: "not_allowed" });

    // A late word on the old words changes the importance alone, and not what the Authority said of the new ones.
    world.session = sampleWorld().session;
    const leftOut = { ...lighter, applies: false };
    const newId = ReqId.parse(corrected.req_id);
    await api.ruleOnCounting({ tenderId, reqId: newId, counting: leftOut, reason: "Lot 2 only" });
    await api.ruleOnCounting({ tenderId, reqId, counting: critical, reason: "Safety first" });
    expect(countingOf(corrected)).toEqual({ ...leftOut, importance: "critical" });
    world.session = bidManagerWorld().session;
    const gate = api.ruleOnGate({ tenderId, reqId: newId, isGate: true, reason: "Clause 6.3.2" });
    await expect(gate).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("fr_42_a_change_for_one_requirement_does_not_carry_over_to_the_next", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const form = await openTask(user, "Change how a requirement counts");
    const choose = (name: RegExp) =>
      user.selectOptions(form.getByLabelText("Requirement"), form.getByRole<HTMLOptionElement>("option", { name }));
    await choose(/lost-time injury/);
    await user.selectOptions(form.getByLabelText("Is it part of this bid?"), "No, it does not apply");
    await choose(/ISO 45001/);
    expect(form.getByLabelText<HTMLSelectElement>("Is it part of this bid?").value).toBe("true");
  });

  it("fr_95_a_good_bid_says_that_it_may_not_go_out_yet_and_a_ready_one_may", async () => {
    const world = closedGates();
    expect(world.desk.readiness).toMatchObject({ good: true, ready: false, others_basis_points: 8_333 });
    const desk = await renderApp({ path: DESK, world });
    expect((await screen.findAllByText("GOOD, NOT READY")).length).toBeGreaterThan(0);
    desk.unmount();
    const readiness = await renderApp({ path: READINESS, world });
    expect(await screen.findByText("Good, but not ready for release yet")).toBeTruthy();
    readiness.unmount();

    const ready = buildScenarioWorld("ready_go", "authority");
    expect(ready.world.desk.readiness).toMatchObject({ good: false, ready: true });
    await renderApp({ path: READINESS, world: ready.world, now: ready.now });
    expect(await screen.findByText("Ready for release")).toBeTruthy();
  });

  it("fr_95_a_critical_requirement_at_zero_holds_a_bid_that_scores_enough", async () => {
    const world = closedGates();
    for (const req of world.desk.requirements) req.status = "met";
    const held = requirement(world, LTI);
    held.weight = CRITICAL_WEIGHT;
    held.counting_ruling = {
      counting: { importance: "critical", needs_document: true, applies: true },
      reason: "The buyer scores safety first",
      ruled_by: ids.key.authority,
      by_authority: true,
      importance_only: false,
      ruled_at: 1,
    };
    held.status = "not_met";
    world.desk.readiness.rule = { kind: "others", at_least_bp: 7_000 };
    recomputeWorldReadiness(world);
    expect(world.desk.readiness).toMatchObject({ blocked: false, open_critical: 1, ready: false, good: false });
    const { unmount } = await renderApp({ path: POLISH, world });
    expect(screen.getByRole("button", { name: "Approve & Release bid" })).toHaveProperty("disabled", true);
    expect(screen.getByText("1 critical requirement stands at 0. It holds the bid, whatever the score.")).toBeTruthy();
    unmount();
    await renderApp({ path: DESK, world });
    expect((await screen.findAllByText("ON HOLD")).length).toBeGreaterThan(0);
    expect(screen.getByText("Critical requirements at 0: 1")).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Action Bucket" })).getAllByText("Stopper")).toHaveLength(1);
  });

  it("fr_42_each_point_of_the_trend_says_what_moved_the_score", async () => {
    await renderApp({ path: READINESS });
    const label = await screen.findByText("Compliance Rail snapshot #3");
    const point = label.closest("li")?.textContent;
    expect(point).toContain("from the work of the team");
    expect(point).toContain("from documents that expired");
    expect(point).toContain("because what counts has changed");
    expect(point).toContain("7 met, 2 in part, 3 open.");
    expect(screen.getByText("Compliance Rail snapshot #1").closest("li")?.textContent).toContain(
      "An earlier formula made this score.",
    );
    expect(screen.getByText("Latest Compliance Rail pass")).toBeTruthy();
  });

  it("c_04_an_answer_without_its_document_counts_half", async () => {
    const user = userEvent.setup();
    const world = closedGates();
    requirement(world, LTI).evidence = [];
    requirement(world, LTI).status = "met";
    recomputeWorldReadiness(world);
    await renderApp({ path: DESK, world });
    await user.click(await screen.findByRole("button", { name: /^HSE \d+%: show the requirements/ }));
    const row = within(screen.getByRole("dialog")).getByText(LTI).closest("tr");
    expect(row?.textContent).toContain("0.5");
    expect(row?.textContent).toContain("Claimed met with nothing attached");
  });

  it.each([
    ["en", "Change how a requirement counts", "How one requirement counts", "Requirement"],
    ["fr", "Changer la façon dont une exigence compte", "Comment compte une exigence", "Exigence"],
  ] as const)("the_panel_passes_axe_and_misses_no_text_in_%s", async (language, change, how, label) => {
    const user = userEvent.setup();
    const world = sampleWorld();
    requirement(world, ISO_45001).counting_ruling = {
      counting: { importance: "critical", needs_document: false, applies: true },
      reason: "Seen on the site of the issuer",
      ruled_by: ids.key.bidManager,
      by_authority: false,
      importance_only: false,
      ruled_at: 1,
    };
    recomputeWorldReadiness(world);
    const { missingKeys } = await renderApp({ path: READINESS, language, world });
    await openTask(user, how);
    const form = await openTask(user, change);
    await user.selectOptions(
      form.getByLabelText(label),
      form.getByRole<HTMLOptionElement>("option", { name: /lost-time/ }),
    );
    await waitFor(() => expect(form.getAllByRole("combobox")).toHaveLength(4));
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });
});
