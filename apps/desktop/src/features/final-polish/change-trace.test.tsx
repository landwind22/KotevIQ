import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, memoryCore, releaseSampleBid, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { ReqId, SectionId, SuggestionId, TenderId } from "../../bindings/schema";
import { answer, expectNoAxeViolations, renderApp } from "../../test/render";

const POLISH = `/tenders/${ids.tender}/final-polish`;
const READINESS = `/tenders/${ids.tender}/readiness`;
const COLD = { timeout: 10_000 };

type User = ReturnType<typeof userEvent.setup>;

const openTrace = async (user: User, name: RegExp | string = "Trace of changes", open = "Show the changes") => {
  const panel = within(await screen.findByRole("region", { name }, COLD));
  await user.click(panel.getByText(open));
  return panel;
};
const entryOf = async (panel: ReturnType<typeof within>, text: RegExp | string) => {
  const entry = (await panel.findByText(text)).closest("li");
  if (!entry) throw new Error(`no entry around ${text}`);
  return within(entry);
};

describe("The trace of changes", () => {
  it("uc_08_names_who_put_a_text_in_the_bid_why_from_where_and_what_the_lead_wrote", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const inspector = within(await screen.findByRole("region", { name: "Review this suggestion" }, COLD));
    expect(inspector.getByRole("heading", { name: "What the lead wrote" })).toBeTruthy();
    await user.type(screen.getByLabelText("Reason for your decision"), "The draft leaves the interval open");
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    await inspector.findByRole("button", { name: "Take back the decision" });

    const panel = await openTrace(user);
    const entry = await entryOf(panel, "The draft leaves the interval open");
    expect(entry.getByText("Text accepted")).toBeTruthy();
    expect(entry.getByText(/^Ngozi Eze, /)).toBeTruthy();
    for (const term of ["The tender asks", "Text", "Source", "Reason", "What the lead wrote"]) {
      expect(entry.getByText(term)).toBeTruthy();
    }
    expect(entry.getByText(/^(Draft v\d+ by|.* had published no draft)/)).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("uc_08_a_decision_that_was_taken_back_stays_in_the_trace", async () => {
    const user = userEvent.setup();
    await renderApp({ path: POLISH });
    const panel = await openTrace(user);
    const before = (await panel.findAllByRole("listitem")).length;
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    await user.type(screen.getByLabelText("Reason for your decision"), "It answers the clause");
    await user.click(inspector.getByRole("button", { name: "Accept insertion" }));
    await user.click(await inspector.findByRole("button", { name: "Take back the decision" }));
    expect(await panel.findByText("Decision taken back")).toBeTruthy();
    // The reason went with the first decision. The next one needs its own.
    expect(screen.getByLabelText<HTMLTextAreaElement>("Reason for your decision").value).toBe("");
    expect(panel.getByText("It answers the clause")).toBeTruthy();
    expect(panel.getAllByRole("listitem").length).toBeGreaterThan(before + 1);
  });

  it("c_19_the_bid_manager_reads_a_released_text_and_its_reason_and_the_draft_but_no_source", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    const texts = async () => {
      const trace = await createApi(memoryCore(world).transport).changeTrace({ tenderId: TenderId.parse(ids.tender) });
      return trace.changes.filter((change) => change.what.kind === "text_decided");
    };
    const own = await texts();
    expect(own.some((change) => change.what.kind === "text_decided" && change.what.sources !== null)).toBe(true);

    world.session.role = "bid_manager";
    expect(await texts()).toEqual([]);
    releaseSampleBid(world);
    const released = await texts();
    expect(released.length).toBeGreaterThan(0);
    for (const { what, lead, reason } of released) {
      expect(what).toMatchObject({ decision: "accepted", sources: null, released_in: world.finalPolish.round });
      expect(reason).toBeTruthy();
      expect(lead.drafts.length).toBeGreaterThan(0);
    }
  });

  it("uc_10_the_bid_manager_opens_the_trace_beside_the_mandatory_gates", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session.role = "bid_manager";
    await renderApp({ path: READINESS, world });
    const panel = await openTrace(user);
    const entry = await entryOf(panel, "Status set by hand");
    expect(entry.getByText(/ \(it was /)).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("uc_08_shows_a_move_with_the_status_it_dropped_and_a_text_that_a_later_release_left_out", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [like] = world.trace.filter((change) => change.what.kind === "text_decided");
    if (like?.what.kind !== "text_decided") throw new Error("fixture changed");
    const erased = [{ title: null, page: null, doc_date: null, passage: null, offered_by: null }];
    world.trace = [
      { ...like, reason: null, what: { ...like.what, decision: "left_out", released_in: 2, sources: erased } },
      { ...like, reason: null, what: { kind: "moved", to: "finance", dropped: "met" } },
    ];
    const { unmount } = await renderApp({ path: POLISH, world });
    const panel = await openTrace(user);
    const left = await entryOf(panel, "Text left out");
    expect(left.getByText("The bid pack of round 2 no longer holds it.")).toBeTruthy();
    expect(left.getByText("The file is no longer in the index of this PC")).toBeTruthy();
    const moved = await entryOf(panel, "Moved to another section");
    expect(moved.getByText(/^Finance\. The status “Met” did not go with it\.$/)).toBeTruthy();
    expect(moved.getByText("None was given. The app does not ask for one here.")).toBeTruthy();
    unmount();

    world.session.role = "bid_manager";
    world.trace = [];
    await renderApp({ path: READINESS, world });
    const theirs = await openTrace(user);
    expect(await theirs.findByText(/^No release has put a text into the bid, and nobody has changed/)).toBeTruthy();
  });

  it("c_10_a_clause_that_moves_after_its_lead_wrote_is_in_the_trace_at_once", async () => {
    const world = sampleWorld();
    const { transport } = memoryCore(world);
    const api = createApi(transport);
    const tenderId = TenderId.parse(ids.tender);
    const drafted = world.desk.sections.find((section) => section.versions.length > 0);
    const to = world.desk.sections.find((section) => section !== drafted);
    const requirement = world.desk.requirements.find((req) => req.section_id === drafted?.section_id);
    if (!to || !requirement) throw new Error("fixture changed");
    const dropped = requirement.status;
    await api.moveRequirement({
      tenderId,
      reqId: ReqId.parse(requirement.req_id),
      toSectionId: SectionId.parse(to.section_id),
    });
    const [newest] = (await api.changeTrace({ tenderId })).changes;
    expect(newest?.what).toEqual({ kind: "moved", to: to.department, dropped });
    expect(newest?.department).toBe(drafted?.department);
  });

  it("uc_10_each_release_holds_its_own_decisions_and_says_which_text_is_gone", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    const api = createApi(memoryCore(world).transport);
    const tenderId = TenderId.parse(ids.tender);
    const as = (key: string) => {
      const holder = world.desk.key_holders.find(({ key_id }) => key_id === key);
      if (!holder) throw new Error("fixture changed");
      Object.assign(world.session, { role: holder.role, person: holder.person, key_id: key });
    };
    const authority = world.session.key_id;
    const bidManager = world.desk.key_holders.find(({ role }) => role === "bid_manager")?.key_id ?? "";
    const added = world.finalPolish.suggestions.find((item) => item.state === "accepted");
    const section = world.desk.sections.find((sec) => sec.department === added?.department);
    if (!added || !section) throw new Error("fixture changed");
    const suggestionId = SuggestionId.parse(added.suggestion_id);
    const releasesOf = async (key: string) => {
      as(key);
      const { changes } = await api.changeTrace({ tenderId });
      return changes.flatMap(({ what }) =>
        what.kind === "text_decided" && what.text === added.text ? [[what.decision, what.released_in]] : [],
      );
    };
    const ownRelease = async () => {
      as(section.owner_key_id);
      return (await api.mySection({ tenderId, sectionId: null })).release;
    };
    const sendBack = async () => {
      const release = await ownRelease();
      if (!release) throw new Error("no release");
      const sectionId = SectionId.parse(section.section_id);
      await api.reviewRelease({ tenderId, sectionId, approvalId: release.approval_id, accepted: false });
    };

    // The lead writes another draft after the decision. It is not the one that counted.
    await api.takeBackSuggestion({ tenderId, suggestionId });
    await api.decideSuggestion({ tenderId, suggestionId, accepted: true, reason: "It gives the interval" });
    const counted = section.versions.length;
    as(section.owner_key_id);
    await api.publishSectionVersion({
      tenderId,
      sectionId: SectionId.parse(section.section_id),
      contentBase64: btoa("Another draft"),
    });
    as(authority);
    await api.releaseBid({ tenderId });
    expect((await ownRelease())?.insertions?.[0]?.decided_with).toEqual({ kind: "draft", seq: counted });
    expect(await releasesOf(authority)).toEqual([
      ["accepted", 1],
      ["taken_back", null],
      ["accepted", null],
    ]);

    await sendBack();
    expect(await releasesOf(bidManager)).toEqual([["accepted", 1]]);
    as(authority);
    await api.takeBackSuggestion({ tenderId, suggestionId });
    await api.releaseBid({ tenderId });
    expect((await ownRelease())?.left_out.map((gone) => gone.text)).toEqual([added.text]);
    expect(await releasesOf(bidManager)).toEqual([
      ["left_out", 2],
      ["accepted", 1],
    ]);
    expect((await releasesOf(authority)).map(([decision]) => decision)).not.toContain("left_out");
  });

  it("c_10_a_status_set_by_hand_does_not_change_what_the_lead_said", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(ids.req.wpsPqr);
    const leadSays = async () =>
      (await api.finalPolish({ tenderId })).suggestions.find((item) => item.req_id === reqId)?.lead.drafts[0]?.status;
    const before = await leadSays();
    expect(before).toBeTruthy();
    await api.overrideRequirement({ tenderId, reqId, status: "not_met", reason: "The registrar took it back" });
    expect(await leadSays()).toBe(before);
  });

  it("uc_08_a_wiped_index_leaves_no_name_and_no_passage_in_the_trace", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    const api = createApi(memoryCore(world).transport);
    const sources = async () => {
      const { changes } = await api.changeTrace({ tenderId: TenderId.parse(ids.tender) });
      return changes.flatMap(({ what }) =>
        what.kind === "text_decided" && what.origin === "own_record" ? (what.sources ?? []) : [],
      );
    };
    expect((await sources()).some((source) => source.title !== null)).toBe(true);
    await api.wipeHeritageIndex();
    expect((await sources()).every((source) => source.title === null && source.passage === null)).toBe(true);
  });

  it("c_10_a_waiver_and_a_gate_say_what_stood_there_before", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [any] = world.trace;
    if (!any) throw new Error("fixture changed");
    const what = [
      { kind: "item_waived", brief: "Bank letter", was_requested: true },
      { kind: "item_waived", brief: "Tax certificate", was_requested: false },
      { kind: "gate_set", was_gate: true, is_gate: true },
      { kind: "gate_set", was_gate: false, is_gate: true },
    ] as const;
    world.trace = what.map((one, at) => ({ ...any, what: one, at: any.at - at }));
    await renderApp({ path: POLISH, world });
    const panel = await openTrace(user);
    expect((await entryOf(panel, "Bank letter")).getByText("Waived (it was Requested)")).toBeTruthy();
    expect((await entryOf(panel, "Tax certificate")).getByText("Waived (it was Open)")).toBeTruthy();
    expect(panel.getByText("It was a mandatory gate already.")).toBeTruthy();
    expect(panel.getByText("It was no mandatory gate.")).toBeTruthy();
  });

  it("uc_08_an_older_change_that_arrives_late_leaves_the_open_entry_open", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [any] = world.trace;
    const [draft] = any?.lead.drafts ?? [];
    if (!any || !draft) throw new Error("fixture changed");
    const lead = {
      ...any.lead,
      drafts: [
        { ...draft, seq: 2 },
        { ...draft, seq: 1, status: null },
      ],
    };
    const newest = {
      ...any,
      lead,
      reason: "The newest change",
      what: { kind: "gate_set", was_gate: false, is_gate: true },
    };
    world.trace = [newest as (typeof world.trace)[number]];
    await renderApp({ path: POLISH, world });
    const panel = await openTrace(user);
    const details = async (text: string) => (await panel.findByText(text)).closest("li")?.querySelector("details");
    await user.click(await panel.findByText("1 earlier draft"));
    expect((await details("The newest change"))?.open).toBe(true);

    const late = { ...newest, reason: "It arrived late", at: any.at - 1 };
    world.trace = [...world.trace, late as (typeof world.trace)[number]];
    // Any decision on this screen reads the trace again.
    await user.type(screen.getByLabelText("Reason for your decision"), "It answers the clause");
    await user.click(screen.getByRole("button", { name: "Accept insertion" }));
    expect((await details("It arrived late"))?.open).toBe(false);
    expect((await details("The newest change"))?.open).toBe(true);
  });

  it("c_11_a_lead_is_never_shown_the_trace_and_is_refused_it", async () => {
    const { core } = await renderApp({ path: READINESS, world: leadWorld() });
    await screen.findByRole("heading", { level: 1 }, COLD);
    expect(screen.queryByRole("region", { name: "Trace of changes" })).toBeNull();
    const asked = createApi(core.transport).changeTrace({ tenderId: TenderId.parse(ids.tender) });
    await expect(asked).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("uc_10_the_lead_reads_what_went_into_the_own_section_and_why", async () => {
    const user = userEvent.setup();
    const { world, now } = buildScenarioWorld("ready_go", "authority");
    const { unmount } = await renderApp({ world, now, path: POLISH });
    const release = within(await screen.findByRole("region", { name: "Release the bid" }, COLD));
    await user.click(release.getByRole("button", { name: "Approve & Release bid" }));
    await answer(user, "Release the bid");
    await release.findByText(/Accepted insertions are sealed/);
    const added = world.finalPolish.suggestions.find((item) => item.state === "released");
    if (!added) throw new Error("fixture changed");
    unmount();

    const section = world.desk.sections.find((sec) => sec.department === added.department);
    const owner = world.desk.key_holders.find((holder) => holder.key_id === section?.owner_key_id);
    if (!section || !owner) throw new Error("fixture changed");
    Object.assign(world.session, { role: "department_lead", person: owner.person, key_id: owner.key_id });
    await renderApp({ world, now });
    const mine = within(await screen.findByRole("region", { name: /^Release of round/ }, COLD));
    expect(mine.getByText(added.text)).toBeTruthy();
    expect(mine.getByText(`Reason: ${added.decided?.reason}`)).toBeTruthy();
    expect(
      mine.getByText(/^(External · )?(Your draft v\d+ was the latest one|You had published no draft)/),
    ).toBeTruthy();
    for (const other of world.finalPolish.suggestions) {
      if (other.department !== added.department) expect(mine.queryByText(other.text)).toBeNull();
    }
    await expectNoAxeViolations();
  });

  it("says_that_the_trace_could_not_be_read_and_reads_it_again", async () => {
    const user = userEvent.setup();
    let fails = true;
    await renderApp({
      path: POLISH,
      around: (transport) => async (command, args) => {
        if (command === "change_trace" && fails) throw { code: "unavailable", message: "" };
        return transport(command, args);
      },
    });
    const panel = await openTrace(user);
    expect(await panel.findByText("The changes could not be read.", {}, COLD)).toBeTruthy();
    fails = false;
    await user.click(panel.getByRole("button", { name: "Try again" }));
    expect((await panel.findAllByRole("listitem")).length).toBeGreaterThan(0);
  });

  it("passes_axe_and_is_translated_with_the_changes_open", async () => {
    for (const [language, open] of [
      ["en", "Show the changes"],
      ["fr", "Afficher les modifications"],
    ] as const) {
      const user = userEvent.setup();
      const { missingKeys, unmount } = await renderApp({ path: POLISH, language });
      const panel = await openTrace(user, /^(Trace of changes|Trace des modifications)$/, open);
      expect((await panel.findAllByRole("listitem")).length).toBeGreaterThan(0);
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
