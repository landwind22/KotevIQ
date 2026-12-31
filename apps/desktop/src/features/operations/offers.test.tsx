import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi, type Transport } from "../../bindings/api";
import { ids, type MemoryWorld, memoryCore, releaseSampleBid, SAMPLE_NOW, sampleWorld } from "../../bindings/memory";
import { OfferedPassages, ReqId, Sha256Hex, TenderId } from "../../bindings/schema";
import { COLD, expectNoAxeViolations, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;
const POLISH = `/tenders/${ids.tender}/final-polish`;
const LEDGER = "Signed LTI and TRIR safety ledger 2022-2026";
const OFFER = `Offer to the Authority: ${LEDGER}, page 2`;
const WORDS = /4\.82 million work-hours/;

const region = async (name: string) => within(await screen.findByRole("region", { name }, COLD));

function asBidManager(world = sampleWorld()): MemoryWorld {
  world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
  return world;
}

const asAuthority = (world: MemoryWorld): MemoryWorld => {
  world.session = { ...world.session, key_id: ids.key.authority, person: "Ngozi Eze", role: "authority" };
  return world;
};

/** Searches the past bids and gives the passages found. */
async function search(user: ReturnType<typeof userEvent.setup>, words: string) {
  const past = await region("Search past bids");
  await user.type(past.getByLabelText("Search past bids and Reference Library"), `${words}{Enter}`);
  await past.findByRole("list", { name: "Passages found" });
  return past;
}

async function offerLedger(user: ReturnType<typeof userEvent.setup>) {
  const past = await search(user, "LTI TRIR");
  await user.click(await past.findByRole("button", { name: OFFER }));
  await user.selectOptions(await past.findByLabelText("Requirement that it answers"), ids.req.ltiStats);
  await user.type(past.getByLabelText("Why it fits"), "  The latest\tfigures ");
  await user.click(past.getByRole("button", { name: "Offer the passage" }));
  const said = await past.findByText(/^Offered\. It is in your list below/);
  await waitFor(() => expect(document.activeElement).toBe(said));
  return past;
}

describe("A file that a search holds back", () => {
  const PASSPORTS = "Directors' CVs and passport copies 2026";

  it("fr_16_is_offered_only_after_a_person_allowed_it_and_can_be_held_back_again", async () => {
    const user = userEvent.setup();
    const { core, missingKeys } = await renderApp({ path: OPS, world: asBidManager() });
    const past = await search(user, "passport");
    const row = past.getByText(PASSPORTS).closest("li");
    if (!row) throw new Error("the passage is not in a list");
    const hit = within(row);
    const flags = within(hit.getByRole("list", { name: "What KotevIQ found in this file" }));
    expect(flags.getAllByRole("listitem").map((flag) => flag.textContent)).toEqual([
      "Identity document",
      "Personal details of directors",
    ]);
    expect(hit.queryByRole("button", { name: /^Offer to the Authority/ })).toBeNull();
    await expectNoAxeViolations();

    await user.click(hit.getByRole("button", { name: `Allow this file: ${PASSPORTS}` }));
    expect(await hit.findByRole("button", { name: /^Offer to the Authority/ })).toBeTruthy();
    expect(hit.getByRole("status").textContent).toMatch(/^A person on this PC allowed the file with these warnings/);
    expect(core.calls.find((call) => call.command === "allow_reuse")?.args).toEqual({
      contentHash: "64".repeat(32),
      flags: ["identity_document", "director_personal_details"],
      clients: [],
      isAllowed: true,
    });
    await user.click(hit.getByRole("button", { name: `Hold it back again: ${PASSPORTS}` }));
    await waitFor(() => expect(hit.queryByRole("button", { name: /^Offer to the Authority/ })).toBeNull());
    expect(missingKeys).toEqual([]);
  });

  it("fr_16_a_decision_that_was_not_saved_says_so_and_changes_nothing", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: OPS,
      world: asBidManager(),
      around: (transport) => async (command, args) => {
        if (command === "allow_reuse") throw { code: "unavailable", message: "" };
        return transport(command, args);
      },
    });
    const past = await search(user, "passport");
    await user.click(past.getByRole("button", { name: `Allow this file: ${PASSPORTS}` }));
    expect(await past.findByText("The decision was not saved. Try again.")).toBeTruthy();
    expect(past.getByRole("button", { name: `Allow this file: ${PASSPORTS}` })).toBeTruthy();
  });

  it("fr_16_a_search_that_began_before_the_decision_does_not_hide_it", async () => {
    const user = userEvent.setup();
    let isLate = false;
    let arrive = () => {};
    const late = new Promise<void>((resolve) => {
      arrive = resolve;
    });
    const { core } = await renderApp({
      path: OPS,
      world: asBidManager(),
      around: (transport) => async (command, args) => {
        const reply = structuredClone(await transport(command, args));
        if (command === "heritage_search" && isLate) {
          isLate = false;
          await late;
        }
        return reply;
      },
    });
    const past = await search(user, "passport");
    isLate = true;
    await user.type(past.getByLabelText("Search past bids and Reference Library"), "{Enter}");
    await waitFor(() => expect(isLate).toBe(false));
    await user.click(past.getByRole("button", { name: `Allow this file: ${PASSPORTS}` }));
    expect(await past.findByRole("button", { name: `Hold it back again: ${PASSPORTS}` })).toBeTruthy();
    arrive();
    await waitFor(() => expect(core.calls.filter((call) => call.command === "heritage_search")).toHaveLength(3));
    await waitFor(() => expect(past.getByRole("button", { name: "Search" })).toHaveProperty("disabled", false));
    expect(past.getByRole("button", { name: `Hold it back again: ${PASSPORTS}` })).toBeTruthy();
  });

  it("fr_16_two_decisions_on_one_file_are_taken_one_after_the_other_as_the_person_saw_them", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = Object.values(world.heritageCorpus)
      .flat()
      .find((hit) => hit.title === PASSPORTS);
    if (!first) throw new Error("fixture changed");
    const SECOND = `${PASSPORTS}, page 2`;
    world.heritageCorpus.legal_hr_national_content.push({ ...first, hit_id: ids.req.ltiStats, title: SECOND });
    const sent: unknown[] = [];
    let arrive = () => {};
    const late = new Promise<void>((resolve) => {
      arrive = resolve;
    });
    await renderApp({
      path: OPS,
      world,
      around: (transport) => async (command, args) => {
        if (command === "allow_reuse") {
          sent.push(args?.isAllowed);
          if (sent.length === 1) await late;
        }
        return transport(command, args);
      },
    });
    const past = await search(user, "passport");
    for (const title of [PASSPORTS, SECOND]) {
      await user.click(past.getByRole("button", { name: `Allow this file: ${title}` }));
    }
    expect(sent).toEqual([true]);
    arrive();
    await waitFor(() => expect(sent).toEqual([true, true]));
    for (const title of [PASSPORTS, SECOND]) {
      expect(await past.findByRole("button", { name: `Hold it back again: ${title}` })).toBeTruthy();
    }
  });

  it("fr_16_the_sample_core_tells_a_client_from_french_words_and_from_its_other_spellings", async () => {
    const world = asAuthority(sampleWorld());
    const api = createApi(memoryCore(world).transport);
    const [hit] = world.heritageCorpus.hse;
    if (!hit) throw new Error("fixture changed");
    const named = async (excerpt: string, ...clients: string[]) => {
      hit.excerpt = excerpt;
      await api.setOrganisationNames({ names: ["Kestrel Marine Ltd"], clients });
      return [hit.other_clients, hit.is_held];
    };
    for (const words of ["Nous sommes d'avis de confirmer.", "Nous sommes d\u2019avis de confirmer."]) {
      expect(await named(words, "Davis")).toEqual([[], false]);
      expect(await named(words, "D'Avis")).toEqual([["D'Avis"], true]);
    }
    expect(await named("Le certificat d'Avis est bon.", "Avis")).toEqual([["Avis"], true]);
    expect(await named("Le justificatif d'une construction.", "Dune Construction")).toEqual([[], false]);
    expect(await named("Hot work for L'Oréal.", "Loreal", "L'Oreal")).toEqual([["Loreal"], true]);
    expect(await named("Hot work for Okpai Power Ltd.", "Okpai Power Ltd")).toEqual([["Okpai Power Ltd"], true]);
    const { content_hash, flags, other_clients } = hit;
    const contentHash = Sha256Hex.parse(content_hash);
    await api.allowReuse({ contentHash, flags, clients: other_clients, isAllowed: true });
    expect(await named("Hot work for Okpai Power Ltd.", "Okpai Power")).toEqual([["Okpai Power Ltd"], false]);

    for (const [buyer, short] of [
      ["National Energy Authority Ltd", "NEA"],
      ["Direction générale des impôts", "DGI"],
      ["NEA", "National Energy Authority Ltd"],
    ] as const) {
      world.desk.tender.buyer = buyer;
      expect(await named(`Our work for ${short}.`, short)).toEqual([[], false]);
      expect(await named("Our work for NEB.", "NEB")).toEqual([["NEB"], true]);
    }
  });

  it("fr_13_a_passage_whose_validity_has_ended_says_so", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS, world: asBidManager() });
    const past = await search(user, "statistics");
    expect(past.getByText("Validity ended")).toBeTruthy();
    expect(past.getByText(/expired 31 Dec 2026/)).toBeTruthy();
  });

  it("fr_13_a_passage_with_one_date_that_is_over_shows_the_next_one_as_a_date_to_come", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    for (const hit of world.heritageCorpus.hse) {
      if (hit.age.includes("expired")) Object.assign(hit, { age: ["partly_expired"], expires_on: "2027-06-30" });
    }
    await renderApp({ path: OPS, world });
    const past = await search(user, "statistics");
    expect(past.getByText("Validity partly ended")).toBeTruthy();
    expect(past.getByText(/expires 30 Jun(e)? 2027/)).toBeTruthy();
  });
});

describe("Passages that the Bid Manager offers", () => {
  it("fr_110_the_bid_manager_offers_a_passage_for_a_requirement_and_takes_it_back", async () => {
    const user = userEvent.setup();
    const { core, missingKeys } = await renderApp({ path: OPS, world: asBidManager() });
    const mine = await region("Offered to the Authority");
    expect(await mine.findByText(/^You have offered nothing for this tender/)).toBeTruthy();

    await offerLedger(user);
    expect(core.calls.find((call) => call.command === "offer_passage")?.args).toEqual({
      tenderId: ids.tender,
      reqId: ids.req.ltiStats,
      contentHash: "32".repeat(32),
      passageHash: "32".repeat(32),
      note: "The latest figures",
    });
    const row = within(await mine.findByRole("listitem"));
    for (const words of [LEDGER, WORDS, "Why it fits: The latest figures", /Offered by Ibrahim Sule/]) {
      expect(row.getByText(words)).toBeTruthy();
    }
    await expectNoAxeViolations();

    await user.click(row.getByRole("button", { name: `Take back: ${LEDGER}, page 2, Clause 6.3.2, page 23` }));
    expect(
      await mine.findByText(`${LEDGER} is taken back. A text that the Authority accepted from it stays in the bid.`),
    ).toBeTruthy();
    expect(mine.queryByRole("listitem")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Offered to the Authority" }));
    expect(missingKeys).toEqual([]);
  });

  it("fr_110_a_document_of_others_has_no_button_and_the_authority_has_none_at_all", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const [ours] = world.heritageCorpus.qa_qc;
    if (!ours) throw new Error("fixture changed");
    const theirs = {
      ...ours,
      hit_id: ids.org,
      title: "Welding certificate of a partner",
      ownership: "not_ours" as const,
    };
    world.heritageCorpus.qa_qc.push(theirs);
    const first = await renderApp({ path: OPS, world });
    const past = await search(user, "welding");
    expect(await past.findByRole("button", { name: /^Offer to the Authority: Mainline welding ITP/ })).toBeTruthy();
    expect(past.getByText("Welding certificate of a partner")).toBeTruthy();
    expect(past.queryByRole("button", { name: /^Offer to the Authority: Welding certificate/ })).toBeNull();
    first.unmount();

    await renderApp({ path: OPS });
    const authority = await search(user, "welding");
    expect(authority.queryByRole("button", { name: /^Offer / })).toBeNull();
    expect(screen.queryByRole("region", { name: "Offered to the Authority" })).toBeNull();
  });

  it.each([
    ["released", "The bid is released, so nothing more can be offered."],
    ["closed", "The tender is closed, so nothing more can be offered."],
  ])("fr_110_says_why_nothing_can_be_offered_when_it_is_%s", async (closed, why) => {
    const user = userEvent.setup();
    const world = asBidManager();
    if (closed === "released") releaseSampleBid(world);
    if (closed === "closed") world.finalPolish.tender_status = "closed";
    await renderApp({ path: OPS, world });
    expect(await (await region("Offered to the Authority")).findByText(why)).toBeTruthy();
    expect((await search(user, "LTI TRIR")).queryByRole("button", { name: /^Offer / })).toBeNull();
  });

  it("g_36_a_bid_manager_on_the_hosted_service_can_offer_a_passage", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.isHosted = true;
    await renderApp({ path: OPS, world });
    await offerLedger(user);
    const mine = await region("Offered to the Authority");
    expect(await mine.findByText(LEDGER)).toBeTruthy();
    expect(mine.getByText(WORDS)).toBeTruthy();
  });

  it("fr_110_a_change_that_waits_for_the_shared_folder_is_not_said_to_have_arrived", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.offersUnsent = true;
    await renderApp({ path: OPS, world });
    const past = await search(user, "LTI TRIR");
    await user.click(await past.findByRole("button", { name: OFFER }));
    await user.selectOptions(await past.findByLabelText("Requirement that it answers"), ids.req.ltiStats);
    await user.click(past.getByRole("button", { name: "Offer the passage" }));
    expect(await past.findByText(/^Offered on this PC\. The shared folder is out of reach/)).toBeTruthy();
    const mine = await region("Offered to the Authority");
    expect(mine.getByText(/^The Authority does not have your last change yet/)).toBeTruthy();
    await user.click(mine.getByRole("button", { name: /^Take back: / }));
    expect(await mine.findByText(/is taken back on this PC\. The Authority can still use it/)).toBeTruthy();
  });

  it("fr_110_a_refused_passage_keeps_the_form_and_says_what_can_be_wrong", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: OPS,
      world: asBidManager(),
      around: (transport) => async (command, args) => {
        if (command === "offer_passage") throw { code: "refused", message: "" };
        return transport(command, args);
      },
    });
    const past = await search(user, "LTI TRIR");
    await user.click(await past.findByRole("button", { name: OFFER }));
    await user.selectOptions(await past.findByLabelText("Requirement that it answers"), ids.req.ltiStats);
    await user.click(past.getByRole("button", { name: "Offer the passage" }));
    expect(await past.findByText(/^This passage cannot be offered/)).toBeTruthy();
    expect(past.getByLabelText<HTMLSelectElement>("Requirement that it answers").value).toBe(ids.req.ltiStats);
  });

  it("fr_110_the_authority_reads_the_passage_and_the_draft_says_who_offered_it", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.finalPolish.suggestions = world.finalPolish.suggestions.filter((item) => item.req_id !== ids.req.ltiStats);
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();

    await renderApp({ path: POLISH, world: asAuthority(world) });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(WORDS)).toBeTruthy();
    expect(theirs.getByText("Why it fits: The latest figures")).toBeTruthy();
    expect(theirs.queryByRole("button", { name: /^Take back/ })).toBeNull();

    const draft = await region("Ask for a suggestion");
    await user.selectOptions(draft.getByLabelText("Requirement"), ids.req.ltiStats);
    expect(await draft.findByText(/^The Bid Manager offered a passage for this requirement/)).toBeTruthy();
    await user.click(draft.getByRole("button", { name: "Draft a suggestion" }));
    await user.click(await draft.findByRole("button", { name: "Show the suggestion" }));
    await waitFor(() => expect(screen.getAllByText("Offered by Ibrahim Sule")).toHaveLength(1));
    await expectNoAxeViolations();
  });

  it("fr_110_a_passage_that_proves_nothing_is_not_said_to_carry_the_draft", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.finalPolish.suggestions = world.finalPolish.suggestions.filter((item) => item.req_id !== ids.req.ltiStats);
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    world.offers = (world.offers ?? []).map((offer) => ({ ...offer, ownership: "unknown" as const, may_prove: false }));

    await renderApp({ path: POLISH, world: asAuthority(world) });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(/has not found the name of your organisation in its document/)).toBeTruthy();
    const draft = await region("Ask for a suggestion");
    await user.selectOptions(draft.getByLabelText("Requirement"), ids.req.ltiStats);
    expect(draft.queryByText(/^The Bid Manager offered a passage for this requirement/)).toBeNull();
    await user.click(draft.getByRole("button", { name: "Draft a suggestion" }));
    expect(await draft.findByText(/the text failed a check and was discarded/)).toBeTruthy();
    expect(screen.queryByText("Offered by Ibrahim Sule")).toBeNull();
  });

  it("fr_110_a_passage_from_a_document_that_became_a_tender_says_so", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    world.offers = (world.offers ?? []).map((offer) => ({
      ...offer,
      ownership: "not_ours" as const,
      may_prove: false,
    }));
    await renderApp({ path: POLISH, world: asAuthority(world) });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(/^No draft rests on this passage\. It is from a tender document/)).toBeTruthy();
    expect(theirs.getByText("Not ours")).toBeTruthy();
    expect(theirs.queryByText(/has not found the name/)).toBeNull();
  });

  it("fr_16_an_offer_that_is_held_back_later_tells_each_reader_what_they_can_do", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    const because =
      (withheld: "held_here" | "names_client") =>
      (transport: Transport) =>
      async (command: string, args?: Record<string, unknown>) => {
        const reply = await transport(command, args);
        if (command !== "offered_passages") return reply;
        const { offers, ...rest } = OfferedPassages.parse(reply);
        return { ...rest, offers: offers.map((offer) => ({ ...offer, withheld })) };
      };
    const mine = await renderApp({ path: OPS, world, around: because("held_here") });
    const own = await region("Offered to the Authority");
    expect(
      await own.findByText(/^The Authority does not get this passage, because its file is held back/),
    ).toBeTruthy();
    mine.unmount();

    const other = await renderApp({ path: POLISH, world: asAuthority(world), around: because("names_client") });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(/^No draft rests on this passage for now, because it names another client/)).toBeTruthy();
    expect(theirs.queryByText(/held back on this PC|holds the same document back/)).toBeNull();
    await expectNoAxeViolations();
    const draft = within(await screen.findByRole("region", { name: "Ask for a suggestion" }));
    const clause = world.offers?.[0]?.req_id ?? "";
    await user.selectOptions(draft.getByRole("combobox"), clause);
    expect(draft.queryByText(/The draft rests on it first/)).toBeNull();
    other.unmount();

    await renderApp({ path: POLISH, world: asAuthority(world), around: because("held_here") });
    const here = await region("Offered by the Bid Manager");
    expect(here.getByText(/because this PC holds the same document back/)).toBeTruthy();
  });

  it("fr_16_the_sample_core_holds_back_the_offer_of_a_held_file_and_no_other_with_the_same_words", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.finalPolish.suggestions = world.finalPolish.suggestions.filter((item) => item.req_id !== ids.req.ltiStats);
    for (const section of Object.values(world.sections)) section.material = [];
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    const hits = Object.values(world.heritageCorpus).flat();
    const ledger = hits.find((hit) => hit.title === LEDGER);
    if (!ledger) throw new Error("fixture changed");
    const copy = { ...ledger, hit_id: ids.org, content_hash: "ab".repeat(32), flags: ["confidential" as const] };
    world.heritageCorpus.hse.push(copy);
    const api = createApi(memoryCore(asAuthority(world)).transport);
    const tenderId = TenderId.parse(ids.tender);
    const enter = (...clients: string[]) => api.setOrganisationNames({ names: ["Kestrel Marine Ltd"], clients });
    await enter();
    expect(copy.is_held).toBe(true);
    expect((await api.offeredPassages({ tenderId })).offers).toHaveLength(1);

    ledger.flags = ["confidential"];
    await enter();
    expect((await api.offeredPassages({ tenderId })).offers).toHaveLength(0);
    const reqId = ReqId.parse(ids.req.ltiStats);
    const draft = async () => {
      const { outcome, held_offers } = await api.draftSuggestion({ tenderId, reqId });
      return [outcome.result === "gap" ? outcome.reason : outcome.result, held_offers];
    };
    // The Authority's PC knows nothing of a file that is held back on the one of the Bid Manager.
    expect(await draft()).toEqual(["no_matching_files", []]);
    ledger.flags = [];
    await enter("HSE Director");
    expect(await draft()).toEqual(["only_held_offers", [LEDGER]]);
    await enter();
    expect(await draft()).toEqual(["suggested", []]);
    const state = () => world.finalPolish.suggestions.find((item) => item.req_id === ids.req.ltiStats)?.state;
    expect(state()).toBe("passed_checks");
    ledger.flags = ["confidential"];
    await enter();
    expect(state()).toBe("offer_held_back");

    // The whole file is held back, and a search of another day finds other words of it.
    ledger.excerpt = "Another passage of the same file.";
    await enter();
    expect((await api.offeredPassages({ tenderId })).offers).toHaveLength(0);

    // The Bid Manager offers the same words again from the other file, and the suggestion goes with the offer.
    copy.flags = [];
    await enter();
    const { content_hash: contentHash, passage_hash: passageHash } = copy;
    const theirs = createApi(memoryCore(asBidManager(world)).transport);
    await theirs.offerPassage({ tenderId, reqId, contentHash, passageHash, note: null });
    asAuthority(world);
    await enter();
    expect(state()).toBe("passed_checks");
    copy.flags = ["confidential"];
    await enter();
    expect(state()).toBe("offer_held_back");
  });

  it("fr_16_the_sample_core_knows_an_offer_again_that_was_taken_back", async () => {
    const world = asBidManager();
    for (const section of Object.values(world.sections)) section.material = [];
    world.finalPolish.suggestions = [];
    const ledger = Object.values(world.heritageCorpus)
      .flat()
      .find((hit) => hit.title === LEDGER);
    if (!ledger) throw new Error("fixture changed");
    const copy = { ...ledger, hit_id: ids.org, content_hash: "ab".repeat(32) };
    world.heritageCorpus.hse.push(copy);
    // One core for both people, because each one counts its new IDs from the start.
    const api = createApi(memoryCore(world).transport);
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(ids.req.ltiStats);
    const offer = ({ content_hash, passage_hash }: typeof ledger) =>
      api.offerPassage({ tenderId, reqId, contentHash: content_hash, passageHash: passage_hash, note: null });
    const enter = () => api.setOrganisationNames({ names: ["Kestrel Marine Ltd"], clients: [] });
    const state = () => world.finalPolish.suggestions[0]?.state;
    const [first] = (await offer(ledger)).offers;
    if (!first) throw new Error("nothing was offered");
    asAuthority(world);
    await enter();
    await api.draftSuggestion({ tenderId, reqId });
    ledger.flags = ["confidential"];
    await enter();
    expect(state()).toBe("offer_held_back");

    asBidManager(world);
    expect((await api.withdrawOffer({ tenderId, offerId: first.offer_id })).offers).toHaveLength(0);
    expect((await offer(copy)).offers.map((one) => one.offer_id)).toEqual([first.offer_id]);
    asAuthority(world);
    await enter();
    expect(state()).toBe("passed_checks");
  });

  it("fr_16_the_sample_core_looks_for_a_client_in_the_words_that_were_offered", async () => {
    const world = asBidManager();
    for (const section of Object.values(world.sections)) section.material = [];
    world.finalPolish.suggestions = [];
    const hit = Object.values(world.heritageCorpus)
      .flat()
      .find((one) => one.title === LEDGER);
    if (!hit) throw new Error("fixture changed");
    hit.excerpt = "Safety work for Strasse and for MOH.";
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(ids.req.ltiStats);
    const { content_hash: contentHash, passage_hash: passageHash } = hit;
    const theirs = createApi(memoryCore(world).transport);
    await theirs.offerPassage({ tenderId, reqId, contentHash, passageHash, note: null });
    hit.excerpt = "Another passage of the same file.";
    world.desk.tender.buyer = "Ministry of Health";
    const api = createApi(memoryCore(asAuthority(world)).transport);
    const enter = (...clients: string[]) => api.setOrganisationNames({ names: ["Kestrel Marine Ltd"], clients });
    const offered = async () => (await api.offeredPassages({ tenderId })).offers.length;
    await enter("MOH");
    expect(await offered(), "a short form of the buyer").toBe(1);
    await enter("Straße GmbH");
    expect((await api.offeredPassages({ tenderId })).offers.map((one) => one.withheld)).toEqual(["names_client"]);
    expect((await api.draftSuggestion({ tenderId, reqId })).held_offers).toEqual([LEDGER]);
  });

  it("fr_16_the_offers_are_read_again_once_the_authority_entered_a_client", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    const { core } = await renderApp({ path: POLISH, world: asAuthority(world) });
    expect((await region("Offered by the Bid Manager")).getByText(WORDS)).toBeTruthy();
    const reads = () => core.calls.filter((call) => call.command === "offered_passages").length;
    const before = reads();
    await user.click(screen.getByRole("link", { name: "Organisation" }));
    const clients = await region("Names of other clients");
    await user.type(clients.getByRole("textbox"), "Okpai Power");
    await user.click(clients.getByRole("button", { name: "Save the clients" }));
    expect(await clients.findByText(/^The clients are saved/)).toBeTruthy();
    await user.click(screen.getByRole("link", { name: "Final Polish" }));
    await region("Offered by the Bid Manager");
    await waitFor(() => expect(reads()).toBe(before + 1));
  });

  it("fr_110_a_passage_for_a_clause_that_does_not_apply_says_that_it_is_not_in_the_bid", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    const clause = world.desk.requirements.find((req) => req.req_id === world.offers?.[0]?.req_id);
    if (!clause) throw new Error("no passage was offered");
    clause.counting_ruling = {
      counting: { importance: "normal", needs_document: true, applies: false },
      reason: "Lot 2 only",
      ruled_by: ids.key.bidManager,
      by_authority: false,
      importance_only: false,
      ruled_at: SAMPLE_NOW,
    };
    await renderApp({ path: POLISH, world: asAuthority(world) });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(/^This requirement is no longer in the bid\./)).toBeTruthy();
  });

  it("fr_110_a_passage_goes_on_to_the_corrected_words_of_its_clause", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();
    const authority = asAuthority(world);
    const api = createApi(memoryCore(authority).transport);
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(world.offers?.[0]?.req_id);
    const flagged = await api.raiseDoubt({ tenderId, reqId, acceptedAt: null, kind: "wrong_words", note: "Page 23" });
    const doubtId = flagged.doubts.at(-1)?.doubt_id;
    if (!doubtId) throw new Error("no flag was raised");
    const quote = "State lost-time injury statistics for the last seven years.";
    await api.settleDoubt({ tenderId, doubtId, outcome: "corrected", quote, binding: "required", reason: "Page 23" });
    await renderApp({ path: POLISH, world: authority });
    const theirs = await region("Offered by the Bid Manager");
    expect(theirs.getByText(quote, { exact: false })).toBeTruthy();
    expect(theirs.queryByText(/^This requirement is no longer in the bid\./)).toBeNull();
  });

  it("fr_110_a_source_that_the_bid_manager_offered_outlasts_the_index_of_the_authority", async () => {
    const user = userEvent.setup();
    const world = asBidManager();
    world.finalPolish.suggestions = [];
    const first = await renderApp({ path: OPS, world });
    await offerLedger(user);
    first.unmount();

    await renderApp({ path: POLISH, world: asAuthority(world) });
    const draft = await region("Ask for a suggestion");
    await user.selectOptions(draft.getByLabelText("Requirement"), ids.req.ltiStats);
    await user.click(draft.getByRole("button", { name: "Draft a suggestion" }));
    await user.click(await screen.findByText("Wipe this PC's index of past bids"));
    await user.type(screen.getByLabelText("Type WIPE to confirm"), "WIPE");
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    const inspector = within(screen.getByRole("region", { name: "Review this suggestion" }));
    await waitFor(() =>
      expect(inspector.getByRole("button", { name: "Accept insertion" })).toHaveProperty("disabled", false),
    );
    expect(inspector.queryByText("Source changed or removed")).toBeNull();
  });

  it.each([false, true])("fr_110_a_gap_points_to_the_bid_manager_when_hosted_is_%s", async (isHosted) => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.finalPolish.suggestions = [];
    world.isHosted = isHosted;
    await renderApp({ path: POLISH, world });
    const draft = await region("Ask for a suggestion");
    await user.selectOptions(draft.getByLabelText("Requirement"), ids.req.wpsPqr);
    await user.click(draft.getByRole("button", { name: "Draft a suggestion" }));
    expect(await draft.findByText(/nothing in your files fits/)).toBeTruthy();
    await waitFor(() => expect(draft.queryAllByText(/^The Bid Manager may have a document/)).toHaveLength(1));
  });

  it("fr_110_the_authority_is_told_when_the_list_cannot_be_read", async () => {
    await renderApp({
      path: POLISH,
      around: (transport) => async (command, args) => {
        if (command === "offered_passages") throw { code: "internal", message: "" };
        return transport(command, args);
      },
    });
    const theirs = await region("Offered by the Bid Manager");
    expect(await theirs.findByText(/^The list of offered passages could not be read/)).toBeTruthy();
  });
});
