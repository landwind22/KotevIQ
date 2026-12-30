import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, leadWorld, type MemoryWorld, sampleWorld } from "../../bindings/memory";
import { COLD, expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;
const READINESS = `/tenders/${ids.tender}/readiness`;

const region = async (name: string) => within(await screen.findByRole("region", { name }, COLD));
const history = () => region("Winning history: what won and lost bids have in common");
const quality = (language: "en" | "fr" = "en") =>
  region(
    language === "fr"
      ? "Qualité des offres\u00a0: les points faibles qui reviennent"
      : "Submission quality: what our bids were weak in",
  );

const asBidManager = (world: MemoryWorld): MemoryWorld => ({
  ...world,
  session: { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" },
});

describe("The two ways to learn", () => {
  it("fr_109_the_winning_history_says_how_sure_each_difference_is", async () => {
    await renderApp({ path: OPS });
    const panel = await history();
    expect(
      await panel.findByText(/^5 of 10 decided bids were won\. With this many bids, the true share can still lie/),
    ).toBeTruthy();
    const table = within(panel.getByRole("table", { name: "Won bids compared" }));
    const own = within(table.getByRole("row", { name: /Buyer: Delta Gas Transmission Ltd/ }));
    expect(own.getByText("This tender has it too")).toBeTruthy();
    expect(own.getByText("3 of 4 won (75%)")).toBeTruthy();
    expect(own.getByText("2 of 6 won (33%)")).toBeTruthy();
    expect(own.getByText("A hint. It may be chance.")).toBeTruthy();
    expect(table.queryByText("Clear difference")).toBeNull();
    expect(panel.getByText("Price: 3 bids")).toBeTruthy();
    expect(panel.getByText(/^Once ten decided bids have a debrief/)).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_109_with_few_decided_bids_it_compares_nothing", async () => {
    const world = sampleWorld();
    world.operations.success_log = world.operations.success_log.slice(0, 1);
    await renderApp({ path: OPS, world });
    const panel = await history();
    expect(
      await panel.findByText("1 of 1 decided bids were won. The comparison starts with the fifth decided bid."),
    ).toBeTruthy();
    expect(panel.queryByRole("table")).toBeNull();
  });

  it("fr_109_a_clear_difference_and_the_words_of_the_debriefs_stand_apart_from_the_hints", async () => {
    const share = (won: number, bids: number, low_bp: number, high_bp: number) => ({
      ...{ won, bids, low_bp, high_bp },
      rate_bp: Math.floor((won * 10_000) / bids),
    });
    const reply = {
      ...{ decided: 40, won: 20, share: share(20, 40, 3_500, 6_500), lost_because: [] },
      patterns: [
        {
          ...{ kind: "open_gate", clear: true, in_this_bid: false },
          ...{ with: share(1, 20, 90, 2_400), without: share(19, 20, 7_600, 9_910) },
        },
      ],
      words: { won: ["kickoff"], lost: [] },
    };
    await renderApp({
      path: OPS,
      around: (transport) => async (command, args) =>
        command === "winning_history" ? reply : transport(command, args),
    });
    const panel = await history();
    const gate = within(await panel.findByRole("row", { name: /A mandatory gate that was open/ }));
    expect(gate.getByText("Clear difference")).toBeTruthy();
    expect(panel.getByText("kickoff")).toBeTruthy();
    expect(panel.getByText("None come back yet.")).toBeTruthy();
  });

  it("fr_109_the_authority_adds_a_past_tender_and_corrects_all_of_it", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    const form = await openTask(user, "Add or correct a tender from before KotevIQ");
    await user.type(form.getByLabelText("Name of the tender"), "Metering skid");
    expect(form.queryByLabelText("Why it was lost (optional)")).toBeNull();
    await user.selectOptions(form.getByLabelText("Outcome"), "lost");
    await user.selectOptions(form.getByLabelText("Why it was lost (optional)"), "delivery_time");
    await user.type(form.getByLabelText("Buyer (optional)"), "Harbour Power Ltd");
    await user.type(form.getByLabelText("What you learned (optional)"), "Six weeks too late");
    await user.click(form.getByRole("button", { name: "Add the tender" }));
    expect(await form.findByText("The tender was added.")).toBeTruthy();
    const panel = await history();
    expect(await panel.findByText(/^5 of 11 decided bids/)).toBeTruthy();
    expect(panel.getByText("Delivery time: 1 bid")).toBeTruthy();

    // A second tender of the name says so and keeps what is typed.
    await user.type(form.getByLabelText("Name of the tender"), "metering skid");
    await user.click(form.getByRole("button", { name: "Add the tender" }));
    expect(await form.findByText(/^A tender with this name is already there/)).toBeTruthy();
    expect(form.getByLabelText<HTMLInputElement>("Name of the tender").value).toBe("metering skid");

    // The entry comes back into the form with everything in it, and an emptied field is empty afterwards.
    await user.selectOptions(form.getByLabelText("What do you want to enter?"), "Correct “Metering skid”");
    expect(form.getByLabelText<HTMLInputElement>("What you learned (optional)").value).toBe("Six weeks too late");
    await user.clear(form.getByLabelText("Buyer (optional)"));
    await user.selectOptions(form.getByLabelText("Outcome"), "won");
    await expectNoAxeViolations();
    await user.click(form.getByRole("button", { name: "Save the correction" }));
    expect(await form.findByText("The entry was corrected.")).toBeTruthy();
    expect(await panel.findByText(/^6 of 11 decided bids/)).toBeTruthy();
    const outcomes = await region("Outcomes of tenders");
    expect(await outcomes.findByRole("row", { name: "Metering skid Won — — Six weeks too late" })).toBeTruthy();
    const sent = core.calls.filter((call) => call.command === "add_past_tender").at(-1)?.args;
    expect(sent).toMatchObject({ buyer: null, lostBecause: null, debrief: "Six weeks too late" });
  });

  it("fr_109_a_correction_that_fails_says_so_and_a_tender_of_the_app_is_not_entered_again", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const [ofTheApp] = world.operations.success_log.filter((row) => row.pack_loaded_at !== null);
    await renderApp({
      path: OPS,
      world,
      around: (transport) => async (command, args) => {
        if (command === "add_past_tender" && args?.corrects) throw { code: "internal", message: "" };
        return transport(command, args);
      },
    });
    const form = await openTask(user, "Add or correct a tender from before KotevIQ");
    await user.type(form.getByLabelText("Name of the tender"), ofTheApp?.title ?? "");
    await user.click(form.getByRole("button", { name: "Add the tender" }));
    expect(await form.findByText(/^A tender with this name is already there/)).toBeTruthy();

    const [entered] = world.operations.success_log.filter((row) => row.pack_loaded_at === null);
    await user.selectOptions(form.getByLabelText("What do you want to enter?"), `Correct “${entered?.title}”`);
    await user.click(form.getByRole("button", { name: "Save the correction" }));
    expect(await form.findByText("The correction was not saved. Try again.")).toBeTruthy();
  });

  it("fr_109_what_the_person_types_while_a_tender_is_saved_stays", async () => {
    const user = userEvent.setup();
    let answer: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      answer = resolve;
    });
    await renderApp({
      path: OPS,
      around: (transport) => async (command, args) => {
        if (command === "add_past_tender") await held;
        return transport(command, args);
      },
    });
    const form = await openTask(user, "Add or correct a tender from before KotevIQ");
    const name = form.getByLabelText<HTMLInputElement>("Name of the tender");
    await user.type(name, "Harbour lights");
    await user.click(form.getByRole("button", { name: "Add the tender" }));
    await user.clear(name);
    await user.type(name, "Road signs");
    answer();
    expect(await form.findByRole("option", { name: "Correct “Harbour lights”" })).toBeTruthy();
    expect(name.value).toBe("Road signs");
  });

  it("fr_109_the_bid_manager_reads_the_history_and_leaves_the_entries_to_the_authority", async () => {
    await renderApp({ path: OPS, world: asBidManager(sampleWorld()) });
    const panel = await history();
    expect(await panel.findByRole("table", { name: "Won bids compared" })).toBeTruthy();
    expect(panel.queryByText("Add or correct a tender from before KotevIQ")).toBeNull();
    expect(panel.queryByText(/^Once ten decided bids have a debrief/)).toBeNull();
  });

  it("fr_108_what_came_back_in_the_bids_says_what_to_do_and_what_this_bid_has_now", async () => {
    await renderApp({ path: READINESS });
    const panel = await quality();
    const entries = await panel.findAllByRole("listitem");
    expect(entries.map((entry) => entry.querySelector("p")?.textContent)).toContain(
      "Finance: Evidence that was out of date",
    );
    const finance = within(entries.find((entry) => entry.textContent?.includes("out of date")) as HTMLElement);
    expect(finance.getByText("In 4 of the last 6 bids. More often lately.")).toBeTruthy();
    expect(finance.getByText(/^Check the dates of certificates on the first day/)).toBeTruthy();
    // What the open bid has now stands first.
    const now = entries.map((entry) => /This bid has it now/.test(entry.textContent ?? ""));
    expect(now[0]).toBe(true);
    expect(now.lastIndexOf(true)).toBeLessThan(now.indexOf(false));
    await expectNoAxeViolations();
  });

  it("fr_108_what_changes_an_answer_reads_the_weaknesses_again", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: READINESS });
    await (await quality()).findAllByRole("listitem");
    const reads = () => core.calls.filter((call) => call.command === "submission_quality").length;
    const before = reads();
    const form = await openTask(user, "Set a status yourself");
    await user.selectOptions(form.getByLabelText("Requirement"), ids.req.iso45001);
    await user.selectOptions(form.getByLabelText("Status"), "met");
    await user.type(form.getByLabelText("Your reason"), "Checked against the original");
    await user.click(form.getByRole("button", { name: "Set the status" }));
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
  });

  it("fr_108_says_from_when_on_it_compares", async () => {
    for (const [language, submissions, words] of [
      ["en", 0, "No other bid was released yet. This starts with the second one."],
      ["en", 1, "1 other bid was released. This starts with the second one."],
      ["en", 3, "Nothing came back in the last 3 bids."],
      ["fr", 0, "Aucune autre offre n’a encore été diffusée. L’analyse commence à la deuxième."],
      ["fr", 1, "1 autre offre a été diffusée. L’analyse commence à la deuxième."],
    ] as const) {
      await renderApp({
        path: READINESS,
        language,
        around: (transport) => async (command, args) =>
          command === "submission_quality" ? { submissions, recurring: [] } : transport(command, args),
      });
      expect(await (await quality(language)).findByText(words)).toBeTruthy();
      cleanup();
    }
  });

  it("fr_108_a_lead_sees_only_what_the_own_department_was_weak_in", async () => {
    await renderApp({ world: leadWorld() });
    const panel = await region("What your department was weak in before");
    expect(panel.getAllByRole("listitem")).toHaveLength(1);
    expect(screen.queryByRole("region", { name: "Submission quality: what our bids were weak in" })).toBeNull();
  });
});
