import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, leadWorld, type MemoryWorld, sampleWorld } from "../../bindings/memory";
import { expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;

const NOTHING_YET: NonNullable<MemoryWorld["gaps"]> = {
  withAuthorityVisible: true,
  library: { version: 0, sources: [] },
  proven: [],
  archive: [],
  closedCount: 0,
};

describe("Tools for this bid", () => {
  it("fr_87_the_status_switch_shows_what_leads_see_now_and_says_when_it_was_refused", async () => {
    const user = userEvent.setup();
    const world = { ...sampleWorld(), gaps: { ...NOTHING_YET, withAuthorityVisible: false } };
    const { core } = await renderApp({ path: OPS, world });
    const task = await openTask(user, "What department leads see");
    const toggle = task.getByRole<HTMLInputElement>("checkbox", {
      name: "Show leads that the Authority has their section",
    });
    await waitFor(() => expect(toggle.disabled).toBe(false));
    expect(toggle.checked).toBe(false);
    await user.click(toggle);
    expect(await task.findByText("Leads now see that you have their section.")).toBeTruthy();
    expect(toggle.checked).toBe(true);
    expect(core.calls).toContainEqual({ command: "set_with_authority_visible", args: { visible: true } });

    world.session.role = "bid_manager";
    await user.click(toggle);
    expect((await task.findByRole("alert")).textContent).toBe("That did not finish. Try again.");
    expect(toggle.checked).toBe(true);
  });

  it("fr_91_fr_93_fr_94_drafts_win_themes_checks_the_layout_and_searches_a_mailbox", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    const win = await openTask(user, "Win themes");
    await user.click(win.getByRole("button", { name: "Draft win themes" }));
    expect((await win.findAllByText("ISO 14001 certificate is on file for this yard.")).length).toBeGreaterThan(0);

    const layout = await openTask(user, "Layout rules of the tender");
    await user.click(layout.getByRole("button", { name: "Check the layout" }));
    expect(await layout.findByText("Page limit")).toBeTruthy();
    expect(layout.getByText(/cannot read the draft of Finance/)).toBeTruthy();
    expect(layout.queryByText(/does not hold the text of every page of the tender/)).toBeNull();

    const mail = await openTask(user, "Search a mailbox");
    await user.type(mail.getByLabelText("Words to find"), "pipeline");
    await user.click(mail.getByRole("button", { name: "Choose a mailbox and search" }));
    expect(await mail.findByText("1 message matches.")).toBeTruthy();
    expect(mail.getByText("Pipeline IT clarifications")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_84_the_bid_manager_has_the_same_tools_and_searches_past_bids_without_a_section", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    const { core } = await renderApp({ path: OPS, world });
    const win = await openTask(user, "Win themes");
    await user.click(win.getByRole("button", { name: "Draft win themes" }));
    expect((await win.findAllByText("ISO 14001 certificate is on file for this yard.")).length).toBeGreaterThan(0);
    const layout = await openTask(user, "Layout rules of the tender");
    await user.click(layout.getByRole("button", { name: "Check the layout" }));
    expect(await layout.findByText("Page limit")).toBeTruthy();
    expect(layout.getByText(/does not hold the text of every page of the tender/)).toBeTruthy();
    expect(layout.getByText(/Reference Library are checked on the Authority’s PC only/)).toBeTruthy();
    // C-10: what leads see of the Authority, and the library everyone relies on, stay with the Authority.
    expect(screen.queryByText("What department leads see")).toBeNull();
    expect(screen.queryByText("Reference Library")).toBeNull();

    const past = within(screen.getByRole("region", { name: "Search past bids" }));
    expect(core.calls.some((call) => call.command === "heritage_search")).toBe(false);
    await user.type(past.getByLabelText("Search past bids and Reference Library"), " ISO 45001{Enter}");
    const found = await past.findByRole("list", { name: "Passages found" });
    const passages = within(found).getAllByRole("listitem").length;
    expect(passages).toBeGreaterThan(0);
    // A screen reader hears the number, not every passage.
    expect(past.getByRole("status").textContent).toBe(`Passages found: ${passages}`);
    expect(past.queryByRole("button", { name: /Attach/ })).toBeNull();
    expect(core.calls).toContainEqual({
      command: "heritage_search",
      args: { tenderId: ids.tender, query: "ISO 45001" },
    });
    await expectNoAxeViolations();
  });

  it("fr_84_a_search_that_failed_runs_again_with_the_same_words", async () => {
    const user = userEvent.setup();
    let tries = 0;
    await renderApp({
      path: OPS,
      around: (transport) => async (command, args) => {
        if (command === "heritage_search") tries += 1;
        if (command === "heritage_search" && tries === 1) throw { code: "internal", message: "" };
        return transport(command, args);
      },
    });
    const past = within(await screen.findByRole("region", { name: "Search past bids" }));
    await user.type(past.getByLabelText("Search past bids and Reference Library"), "ISO 45001{Enter}");
    expect(await past.findByText("The search did not finish. Try again.")).toBeTruthy();
    await user.click(past.getByRole("button", { name: "Search" }));
    expect(await past.findByRole("list", { name: "Passages found" })).toBeTruthy();
    expect(past.queryByText("The search did not finish. Try again.")).toBeNull();
    expect(tries).toBe(2);
  });

  it("fr_94_c_19_installs_a_library_without_a_path_in_the_window", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    const library = await openTask(user, "Reference Library");
    expect(await library.findByText("No library is installed.")).toBeTruthy();
    await user.click(library.getByRole("button", { name: "Choose a library file" }));
    expect(await library.findByText("Version 3 is installed.")).toBeTruthy();
    expect(library.getByText("Local Content Act (licence CC-BY-4.0)")).toBeTruthy();
    expect(core.calls.every((call) => call.args === undefined || !("path" in (call.args ?? {})))).toBe(true);
  });

  it("fr_51_lists_recurring_phrases_after_ten_closed_tenders_and_says_so_before", async () => {
    const user = userEvent.setup();
    const before = await renderApp({ path: OPS });
    expect(
      await (await openTask(user, "Phrases from closed tenders")).findByText("This starts after ten closed tenders."),
    ).toBeTruthy();
    before.unmount();
    await renderApp({ path: OPS, world: { ...sampleWorld(), gaps: { ...NOTHING_YET, closedCount: 10 } } });
    const learned = await openTask(user, "Phrases from closed tenders");
    expect(await learned.findByText("kickoff")).toBeTruthy();
    expect(learned.getByText("pricing")).toBeTruthy();
  });

  it("fr_96_a_lead_lists_files_for_their_successor_and_hands_the_list_over", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    expect(await screen.findByRole("region", { name: "Files for your successor" })).toBeTruthy();
    expect(screen.getByText("Your list is empty.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Hand the list over" })).toBeNull();
    await user.type(screen.getByLabelText("File name"), "plans/yard-hse-plan.pdf");
    await user.click(screen.getByRole("button", { name: "Add to the list" }));
    expect(await screen.findByText(/Type only the name of the file, without its folder/)).toBeTruthy();

    await user.clear(screen.getByLabelText("File name"));
    await user.type(screen.getByLabelText("File name"), "yard-hse-plan.pdf");
    await user.type(screen.getByLabelText("Why it matters (optional)"), "Use the 2025 yard plan");
    await user.click(screen.getByRole("button", { name: "Add to the list" }));
    expect(await screen.findByText("yard-hse-plan.pdf is on your list.")).toBeTruthy();
    expect(screen.getByText("Use the 2025 yard plan")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Hand the list over" }));
    expect(await screen.findByText(/Your list was handed over/)).toBeTruthy();
    expect(core.calls.some((call) => call.command === "hand_over_proven_set")).toBe(true);
    const lists = await openTask(user, "Lists handed over in the team");
    expect(lists.getByText("yard-hse-plan.pdf")).toBeTruthy();
    await expectNoAxeViolations();
  });
});
