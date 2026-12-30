import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, type MemoryWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { DocId, PageNo, ReqId, TenderId } from "../../bindings/schema";
import { COLD, expectNoAxeViolations, renderApp } from "../../test/render";

const READINESS = `/tenders/${ids.tender}/readiness`;
const POLISH = `/tenders/${ids.tender}/final-polish`;
const DESK = `/tenders/${ids.tender}/desk`;
const CERTIFICATE = "The bidder shall hold a valid ISO 45001 certificate.";

const flags = async () => within(await screen.findByRole("region", { name: "Errors of the AI" }, COLD));
const matrix = async () => within(await screen.findByRole("table", { name: "Requirements of every department" }, COLD));

function asBidManager(world: MemoryWorld): MemoryWorld {
  world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
  return world;
}
const asAuthority = (world: MemoryWorld): MemoryWorld => {
  world.session = { ...world.session, key_id: ids.key.authority, person: "Ngozi Eze", role: "authority" };
  return world;
};

async function rowOf(words: string) {
  const row = (await (await matrix()).findByText(words)).closest("tr");
  if (!row) throw new Error(`no row for ${words}`);
  return within(row);
}

async function flag(user: UserEvent, place: ReturnType<typeof within>, kind: string, note: string) {
  await user.click(place.getByRole("button", { name: /^Flag / }));
  await user.selectOptions(place.getByLabelText("What is wrong?"), kind);
  await user.type(place.getByLabelText("What does the source say?"), note);
  await user.click(place.getByRole("button", { name: "Save the flag" }));
  await place.findByText("Flagged as wrong");
}

/** A world in which the Bid Manager has called the certificate read wrong. */
async function flaggedWorld(world = sampleWorld()) {
  const api = createApi(memoryCore(asBidManager(world)).transport);
  await api.raiseDoubt({
    tenderId: TenderId.parse(ids.tender),
    reqId: ReqId.parse(ids.req.iso45001),
    acceptedAt: null,
    kind: "wrong_words",
    note: "The page asks for ISO 45001:2018",
  });
  return world;
}

describe("What the AI got wrong", () => {
  it("fr_107_the_bid_manager_flags_a_requirement_and_can_take_only_their_own_flag_back", async () => {
    const user = userEvent.setup();
    const world = asBidManager(sampleWorld());
    await renderApp({ path: READINESS, world });
    expect((await flags()).getByText("No open flag.")).toBeTruthy();
    await flag(user, await rowOf(CERTIFICATE), "wrong_words", "  The page asks for\tISO 45001:2018 ");

    const panel = await flags();
    const entry = panel.getByRole("listitem");
    expect(entry.textContent).toContain("Ibrahim Sule");
    expect(entry.textContent).toContain("The page asks for ISO 45001:2018");
    expect(entry.textContent).toContain("Words or numbers differ from the source");
    expect(world.desk.readiness).toMatchObject({ open_doubts: 1, ready: false });
    // The Bid Manager finds nothing: only the Authority corrects or leaves out.
    expect(panel.queryByRole("radio")).toBeNull();
    await expectNoAxeViolations();

    await user.type(panel.getByLabelText("Reason"), "I read the wrong page");
    await user.click(panel.getByRole("button", { name: "Take the flag back" }));
    expect(await panel.findByText("No open flag.")).toBeTruthy();
    expect(world.desk.readiness.open_doubts).toBe(0);
    await user.click(panel.getByText("Show the earlier flags"));
    expect((await panel.findByRole("listitem")).textContent).toContain("took the flag back. I read the wrong page");
  });

  it("fr_107_a_bid_manager_reads_the_flag_of_the_authority_and_cannot_settle_it", async () => {
    const world = await flaggedWorld();
    const [doubt] = world.desk.doubts;
    if (!doubt) throw new Error("fixture changed");
    doubt.raised_by = ids.key.authority;
    await renderApp({ path: READINESS, world });
    const panel = await flags();
    expect(panel.getByText("The Authority settles this flag.")).toBeTruthy();
    expect(panel.queryByRole("button", { name: /flag/i })).toBeNull();
  });

  it("fr_107_the_authority_corrects_the_words_and_the_lead_answers_a_new_requirement", async () => {
    const user = userEvent.setup();
    const world = asAuthority(await flaggedWorld());
    await renderApp({ path: READINESS, world });
    const panel = await flags();
    await user.click(panel.getByRole("radio", { name: /The tender says something else/ }));
    const quote = panel.getByLabelText<HTMLTextAreaElement>("The words of the tender");
    expect(quote.value).toBe(CERTIFICATE);
    const settle = panel.getByRole<HTMLButtonElement>("button", { name: "Settle the flag" });
    const binding = panel.getByLabelText("How binding is it?");
    await user.selectOptions(binding, "gate");
    expect(settle.disabled).toBe(true);
    // The words can be right and the meaning wrong.
    await user.selectOptions(binding, "required");
    expect(settle.disabled).toBe(false);
    const corrected = "The bidder shall hold a valid ISO 45001:2018 certificate.";
    await user.clear(quote);
    await user.type(quote, corrected);
    await user.type(panel.getByLabelText("Reason"), "Page 31 names the year");
    await user.click(settle);

    expect(await panel.findByText("No open flag.")).toBeTruthy();
    expect((await rowOf(corrected)).getByText("Assigned")).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Filter"), "superseded");
    expect((await rowOf(CERTIFICATE)).getByText("No longer applies (replaced by newer words)")).toBeTruthy();
    const trace = within(screen.getByRole("region", { name: "Trace of changes" }));
    await user.click(trace.getByText("Show the changes"));
    const entry = (await trace.findByText("Requirement corrected")).closest("li");
    expect(entry?.textContent).toContain(corrected);
    expect(entry?.textContent).toContain("required (it was mandatory gate)");
    expect(entry?.textContent).toContain("Page 31 names the year");
    await expectNoAxeViolations();
  });

  it("fr_107_a_second_flag_on_a_corrected_clause_starts_from_the_corrected_words", async () => {
    const user = userEvent.setup();
    const world = asAuthority(sampleWorld());
    const api = createApi(memoryCore(world).transport);
    const certificate = {
      tenderId: TenderId.parse(ids.tender),
      reqId: ReqId.parse(ids.req.iso45001),
      acceptedAt: null,
    };
    await api.raiseDoubt({ ...certificate, kind: "wrong_words", note: "The page names a year" });
    await api.raiseDoubt({ ...certificate, kind: "wrong_meaning", note: "It is no gate" });
    await renderApp({ path: READINESS, world });
    const panel = await flags();
    const [first, second] = panel.getAllByRole("listitem").map((entry) => within(entry));
    if (!first || !second) throw new Error("two flags expected");
    const quoteOf = (entry: typeof first) => entry.getByLabelText<HTMLTextAreaElement>("The words of the tender");
    for (const entry of [first, second]) {
      await user.click(entry.getByRole("radio", { name: /The tender says something else/ }));
      expect(quoteOf(entry).value).toBe(CERTIFICATE);
    }
    const corrected = "The bidder shall hold a valid ISO 45001:2018 certificate.";
    await user.clear(quoteOf(first));
    await user.type(quoteOf(first), corrected);
    await user.selectOptions(first.getByLabelText("How binding is it?"), "gate");
    await user.type(first.getByLabelText("Reason"), "Page 31 names the year");
    await user.click(first.getByRole("button", { name: "Settle the flag" }));

    await waitFor(() => expect(panel.getAllByRole("radio", { name: /something else/ })).toHaveLength(1));
    await user.click(panel.getByRole("radio", { name: /The tender says something else/ }));
    expect(panel.getByLabelText<HTMLTextAreaElement>("The words of the tender").value).toBe(corrected);

    // The flag that was answered keeps the words that were wrong beside those that replaced them.
    await user.click(panel.getByText("Show the earlier flags"));
    const [open, settled] = await panel.findAllByRole("listitem");
    expect(open?.querySelector("blockquote")?.textContent).toBe(corrected);
    expect(settled?.querySelector("blockquote")?.textContent).toBe(CERTIFICATE);
  });

  it("fr_107_what_the_tender_does_not_ask_for_leaves_the_score_and_stays_on_record", async () => {
    const user = userEvent.setup();
    const world = asAuthority(await flaggedWorld());
    await renderApp({ path: READINESS, world });
    const panel = await flags();
    await user.click(panel.getByRole("radio", { name: /The tender does not ask for this/ }));
    await user.type(panel.getByLabelText("Reason"), "It is an example on page 31");
    await user.click(panel.getByRole("button", { name: "Settle the flag" }));
    await panel.findByText("No open flag.");
    await user.selectOptions(screen.getByLabelText("Filter"), "superseded");
    const row = await rowOf(CERTIFICATE);
    expect(row.getByText("Left out by the Authority")).toBeTruthy();
    expect(row.queryByRole("button", { name: /^Flag / })).toBeNull();
    const lines = world.desk.readiness.sections.flatMap((section) => section.lines);
    expect(lines.some((line) => line.req_id === ids.req.iso45001)).toBe(false);
  });

  it("fr_107_an_open_flag_holds_the_release_and_the_desk_and_final_polish_lead_to_it", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    const reqId = world.desk.requirements.find((req) => req.superseded === null)?.req_id;
    const api = createApi(memoryCore(world).transport);
    expect(world.finalPolish.ready).toBe(true);
    await api.raiseDoubt({
      tenderId: TenderId.parse(ids.tender),
      reqId: ReqId.parse(reqId),
      acceptedAt: null,
      kind: "not_in_source",
      note: "No such clause",
    });
    const says = "1 open flag on the work of the AI holds the release.";
    const { unmount } = await renderApp({ path: DESK, world });
    expect(await screen.findByText(says, {}, COLD)).toBeTruthy();
    expect(screen.getByRole("link", { name: "See the flags" }).getAttribute("href")).toBe(`${READINESS}#ai-doubts`);
    unmount();

    await renderApp({ path: POLISH, world });
    expect(await screen.findByText(says, {}, COLD)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: /Approve & Release bid/ }).disabled).toBe(true);
    expect(screen.queryByText(/All mandatory gates are closed/)).toBeNull();
    await expectNoAxeViolations();
  });

  it("fr_107_a_released_text_that_is_wrong_opens_the_bid_again_and_nobody_can_accept_it_again", async () => {
    const user = userEvent.setup();
    const { world } = buildScenarioWorld("ready_go", "authority");
    const api = createApi(memoryCore(world).transport);
    await api.releaseBid({ tenderId: TenderId.parse(ids.tender) });
    const text = world.finalPolish.suggestions.find((item) => item.state === "released")?.text ?? "";
    const { unmount } = await renderApp({ path: READINESS, world: asBidManager(world) });
    const trace = within(await screen.findByRole("region", { name: "Trace of changes" }, COLD));
    await user.click(trace.getByText("Show the changes"));
    const entry = (await trace.findByText(text)).closest("li");
    if (!entry) throw new Error("no entry around the text");
    await flag(user, within(entry), "weak_source", "The register of 2026 has another number");
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Flagged as wrong"));
    expect(world.desk.tender.status).toBe("approved");
    unmount();

    await renderApp({ path: READINESS, world: asAuthority(world) });
    const panel = await flags();
    // The panel reads the text from the trace: the desk does not hold the texts of the bid.
    expect(await panel.findByText(text)).toBeTruthy();
    expect(panel.queryByRole("radio", { name: /says something else/ })).toBeNull();
    await user.click(panel.getByRole("radio", { name: /Leave it out of the next release/ }));
    expect(panel.getByText(/^The bid is released\. This opens it again/)).toBeTruthy();
    await user.type(panel.getByLabelText("Reason"), "The number is from 2024");
    await user.click(panel.getByRole("button", { name: "Settle the flag" }));
    expect(await panel.findByText("No open flag.")).toBeTruthy();
    expect(world.desk.tender.status).toBe("open");
    expect(world.finalPolish.suggestions.find((item) => item.text === text)).toMatchObject({
      decided: null,
      state: "found_wrong",
    });
    expect(document.activeElement?.id).toBe("ai-doubts");
    // Nobody can flag the same text again before the next release, which goes without it.
    await user.click(within(screen.getByRole("region", { name: "Trace of changes" })).getByText("Show the changes"));
    expect(await screen.findByText("Found wrong. The next release leaves it out.")).toBeTruthy();
    cleanup();

    // No owner sent this round back, so the screens name the flag as the reason.
    for (const path of [DESK, POLISH]) {
      const { unmount: leave } = await renderApp({ path, world });
      expect(await screen.findByText(/^Round 1 no longer counts\. The Authority found a flag/, {}, COLD)).toBeTruthy();
      expect(screen.queryByText(/sent back by/)).toBeNull();
      leave();
    }
    await renderApp({ path: POLISH, world });
    const queue = within(await screen.findByRole("region", { name: "Suggestions to decide" }, COLD));
    await user.click(queue.getByRole("button", { name: /Found wrong/ }));
    expect(await screen.findByText(/^The Authority found this text wrong after a release/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Accept insertion" })).toBeNull();
  });

  it("fr_107_an_open_flag_is_no_hold_once_the_bid_is_released_or_submitted", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    const api = createApi(memoryCore(world).transport);
    const tenderId = TenderId.parse(ids.tender);
    await api.releaseBid({ tenderId });
    const reqId = ReqId.parse(world.desk.requirements.find((req) => req.superseded === null)?.req_id);
    await api.raiseDoubt({ tenderId, reqId, acceptedAt: null, kind: "wrong_words", note: "Another number" });
    const { unmount } = await renderApp({ path: READINESS, world });
    const rules = () => screen.findByRole("region", { name: "Rules of this bid" }, COLD);
    expect((await rules()).textContent).toContain("The released bid has 1 open flag");
    unmount();

    world.desk.tender.status = "submitted";
    await renderApp({ path: READINESS, world });
    expect((await rules()).textContent).not.toContain("open flag");
    expect((await flags()).getByText("The bid takes no more changes, so this flag stays open.")).toBeTruthy();
  });

  it("fr_107_the_page_keeps_its_own_words_beside_a_corrected_requirement", async () => {
    const world = await flaggedWorld();
    const api = createApi(memoryCore(asAuthority(world)).transport);
    const requirement = world.desk.requirements.find((req) => req.req_id === ids.req.iso45001);
    if (!requirement) throw new Error("the sample changed");
    world.desk.rules.components = ["ISO 45001"];
    const quote = "The bidder shall hold a valid certificate for safety at work.";
    const tenderId = TenderId.parse(ids.tender);
    const doubtId = (await api.authorityDesk({ tenderId })).doubts[0]?.doubt_id;
    if (!doubtId) throw new Error("no flag");
    const desk = await api.settleDoubt({
      tenderId,
      doubtId,
      outcome: "corrected",
      quote,
      binding: "required",
      reason: "Read on the page",
    });
    expect(desk.requirements.find((req) => req.quote === quote)?.listed_as).toBe("ISO 45001");
    expect(desk.rules.not_in_tender).toEqual([]);
    const source = { docId: DocId.parse(requirement.doc_id), page: PageNo.parse(requirement.page) };
    const page = await api.openSource(source);
    expect(page.page_text).toContain(requirement.quote);
    expect(page.clauses.map((clause) => clause.quote)).toContain(quote);
    expect(page.clauses.map((clause) => clause.req_id)).not.toContain(ids.req.iso45001);

    const lead = createApi(memoryCore({ ...world, session: leadWorld().session }).transport);
    expect((await lead.openSource(source)).page_text).toBeNull();
  });

  it("fr_107_the_lead_reads_the_flag_and_has_no_button_for_one", async () => {
    const world = await flaggedWorld();
    world.session = leadWorld().session;
    await renderApp({ path: `/tenders/${ids.tender}/my-section`, world });
    expect(
      await screen.findByText(/^Flagged as read wrong: “The page asks for ISO 45001:2018”/, {}, COLD),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Flag / })).toBeNull();
    const api = createApi(memoryCore(world).transport);
    const raised = api.raiseDoubt({
      tenderId: TenderId.parse(ids.tender),
      reqId: ReqId.parse(ids.req.iso45001),
      acceptedAt: null,
      kind: "wrong_words",
      note: "No",
    });
    await expect(raised).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("fr_107_a_flag_that_was_not_saved_says_so_and_keeps_the_words", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: READINESS,
      language: "fr",
      around: (transport) => async (command, args) => {
        if (command === "raise_doubt") throw { code: "refused", retryable: false };
        return transport(command, args);
      },
    });
    const table = within(await screen.findByRole("table", { name: "Exigences de tous les départements" }, COLD));
    const row = (await table.findByText(CERTIFICATE)).closest("tr");
    if (!row) throw new Error("fixture changed");
    const place = within(row);
    await user.click(place.getByRole("button", { name: /^Signaler une erreur\u00a0: / }));
    await user.selectOptions(place.getByLabelText("Qu’est-ce qui est faux ?"), "wrong_meaning");
    await user.type(place.getByLabelText("Que dit la source ?"), "Une seule année");
    await user.click(place.getByRole("button", { name: "Enregistrer le signalement" }));
    await waitFor(() => expect(place.getByRole("alert").textContent).toContain("n’a pas été enregistré"));
    expect(place.getByLabelText<HTMLInputElement>("Que dit la source ?").value).toBe("Une seule année");
  });
});
