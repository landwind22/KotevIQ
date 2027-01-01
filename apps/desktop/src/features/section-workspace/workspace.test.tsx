import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, leadWorld, recomputeWorldReadiness, releaseSampleBid, SAMPLE_NOW } from "../../bindings/memory";
import { SAMPLE_LIBRARY } from "../../bindings/sample-library";
import { TzName, UtcMillis } from "../../bindings/schema";
import { addRequirements, answer, expectNoAxeViolations, renderApp } from "../../test/render";

describe("Section workspace", () => {
  it("n_11_a_department_lead_sees_the_review_alert_on_their_section", async () => {
    await renderApp({ world: leadWorld() });
    expect(await screen.findByText(/Review the approved release for /)).toBeTruthy();
  });

  it("fr_15_the_lead_sees_what_is_missing_marks_it_as_asked_for_and_reads_why_it_was_waived", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    for (const section of world.desk.sections) if (section.section_id === ids.section.hse) section.status = "published";
    recomputeWorldReadiness(world);
    const mine = world.desk.missing_items.find((item) => item.owner_key_id === ids.key.hse && item.status === "open");
    if (!mine) throw new Error("fixture changed");
    await renderApp({ world });
    const requirements = within(await screen.findByRole("region", { name: "Your requirements" }));
    const row = requirements.getByText(mine.brief).closest("li");
    if (!row) throw new Error("the item is not in a list");
    await user.click(within(row).getByRole("button", { name: `Mark as asked for: ${mine.brief}` }));
    await waitFor(() => expect(row.textContent).toContain("Requested"));
    await waitFor(() => expect(document.activeElement).toBe(row));

    const asked = world.desk.missing_items.findIndex((item) => item.item_id === mine.item_id);
    const { status: _, ...rest } = mine;
    world.desk.missing_items[asked] = {
      ...rest,
      status: "waived",
      reason: "A letter will do",
      waived_by: ids.key.authority,
    };
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    await waitFor(() => expect(row.textContent).toContain("Waived"));
    expect(row.textContent).toContain("A letter will do");
    await expectNoAxeViolations();
  });

  it("fr_33_a_section_with_nothing_but_a_missing_item_open_still_names_the_date_and_its_alert_goes_with_the_item", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    const mine = world.desk.missing_items.find((item) => item.owner_key_id === ids.key.hse && item.status === "open");
    const section = world.sections[ids.section.hse];
    if (!mine || !section) throw new Error("fixture changed");
    for (const line of section.readiness?.lines ?? []) line.score = "full";
    for (const requirement of section.requirements) requirement.status = "met";
    world.sectionAlerts = [
      {
        code: "N-09",
        detail: {
          kind: "missing_item_due",
          brief: mine.brief,
          due_at: UtcMillis.parse(SAMPLE_NOW + 86_400_000),
          due_tz: TzName.parse("Africa/Lagos"),
        },
        created_at: SAMPLE_NOW,
      },
    ];
    await renderApp({ world });
    const requirements = within(await screen.findByRole("region", { name: "Your requirements" }));
    expect(requirements.getByText(/Everything here is due by the client’s submission deadline/)).toBeTruthy();
    expect(screen.getByText(new RegExp(`Still missing, due .*: ${mine.brief}`))).toBeTruthy();

    world.sectionAlerts = [];
    await user.click(requirements.getByRole("button", { name: `Mark as asked for: ${mine.brief}` }));
    await waitFor(() => expect(screen.queryByText(new RegExp(`Still missing, due .*: ${mine.brief}`))).toBeNull());
  });

  it("uc_03_a_lead_chooses_the_folders_of_past_bids_and_then_finds_passages", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    world.heritageFolders.scopes = [];
    await renderApp({ world });
    const search = within(await screen.findByRole("region", { name: "Search past bids" }));
    expect(await search.findByText(/^This PC searches no folder yet\./)).toBeTruthy();

    const folders = within(screen.getByRole("region", { name: "Folders of past bids" }));
    await user.click(folders.getByRole("button", { name: "Choose folder and save" }));
    expect(await folders.findByText("Chosen folder")).toBeTruthy();
    await user.click(folders.getByRole("button", { name: "Read new and changed files" }));
    expect(await folders.findByText(/^Files read: 2\./)).toBeTruthy();
    expect(await search.findByText(/^Passages found: [1-9]/)).toBeTruthy();
    expect(search.queryByText(/searches no folder/)).toBeNull();
    await expectNoAxeViolations();
  });

  it("uc_03_somebody_who_runs_the_bid_is_sent_to_operations_for_the_folders", async () => {
    const world = leadWorld();
    world.session.role = "bid_manager";
    world.heritageFolders.scopes = [];
    await renderApp({ world, path: `/tenders/${ids.tender}/my-section` });
    const search = within(await screen.findByRole("region", { name: "Search past bids" }));
    expect(await search.findByText(/Choose one on Operations, under Folders of past bids/)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Folders of past bids" })).toBeNull();
  });

  it.each([
    ["hosted_api", true],
    ["shared_folder", false],
  ] as const)("fr_103_a_lead_joins_the_next_tender_by_its_id_only_on_%s", async (kind, isOffered) => {
    const user = userEvent.setup();
    const world = leadWorld();
    world.place = { kind, folder_name: kind === "shared_folder" ? "Bids" : null, reachable: true };
    const { core } = await renderApp({ world });
    await screen.findByRole("region", { name: "Search past bids" });
    await waitFor(() => expect(core.calls.some((call) => call.command === "work_pack_place")).toBe(true));
    if (!isOffered) {
      expect(screen.queryByRole("region", { name: "Join a tender by its ID" })).toBeNull();
      return;
    }
    const join = within(await screen.findByRole("region", { name: "Join a tender by its ID" }));
    await user.type(join.getByLabelText("Tender ID"), ids.tender);
    await user.click(join.getByRole("button", { name: "Join this tender" }));
    await waitFor(() => expect(core.calls.some((call) => call.command === "join_workpack")).toBe(true));
    await expectNoAxeViolations();
  });

  it("uc_03_folders_that_could_not_be_read_are_not_shown_as_no_folders", async () => {
    await renderApp({
      world: leadWorld(),
      around: (transport) => async (command, args) => {
        if (command === "heritage_folders") throw { code: "internal", message: "" };
        return transport(command, args);
      },
    });
    const folders = within(await screen.findByRole("region", { name: "Folders of past bids" }));
    expect((await folders.findByRole("alert")).textContent).toBe(
      "The list of folders could not be read. Open this screen again.",
    );
    expect(screen.queryByText(/searches no folder/)).toBeNull();
  });

  it("fr_86_a_private_section_says_so_when_the_lead_marks_an_item_as_asked_for", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const requirements = within(await screen.findByRole("region", { name: "Your requirements" }));
    const [button] = requirements.getAllByRole("button", { name: /^Mark as asked for/ });
    const row = button?.closest("li")?.parentElement?.closest("li");
    if (!button || !row) throw new Error("fixture changed");
    await user.click(button);
    expect((await within(row).findByRole("alert")).textContent).toMatch(/private/i);
    expect(core.calls.some((call) => call.command === "request_missing_item")).toBe(true);
  });

  /** The HSE lead has published draft 1, and the Authority has released the bid. */
  function releasedWorld() {
    const world = leadWorld();
    const hse = world.sections[ids.section.hse];
    if (!hse) throw new Error("fixture changed");
    hse.section.status = "published";
    hse.section.versions = [
      {
        version_id: "ab".repeat(32),
        seq: 1,
        author_key_id: ids.key.hse,
        parent_version_id: null,
        created_at: SAMPLE_NOW - 86_400_000,
      },
    ];
    releaseSampleBid(world, SAMPLE_NOW - 3_600_000);
    return world;
  }

  it("uc_10_an_owner_accepts_the_release_and_can_still_send_it_back", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: releasedWorld() });
    const release = within(await screen.findByRole("region", { name: "Release of round 1" }));
    expect(release.getByText(/The bid pack holds draft v1 of your section/)).toBeTruthy();
    const drafts = within(screen.getByRole("region", { name: /Drafts of this section/ }));
    expect(drafts.getByLabelText(/Draft file/)).toHaveProperty("disabled", true);
    expect(drafts.getByText(/send the release back first/)).toBeTruthy();

    await user.click(release.getByRole("button", { name: "Accept the release" }));
    expect(await release.findByText(/^You accepted this release\./)).toBeTruthy();
    expect(release.queryByRole("button", { name: "Accept the release" })).toBeNull();
    expect(document.activeElement?.textContent).toContain("You accepted this release.");

    await user.click(release.getByRole("button", { name: "Send the release back…" }));
    await answer(user, "Cancel");
    expect(core.calls.filter((call) => call.command === "review_release")).toHaveLength(1);
    await user.click(release.getByRole("button", { name: "Send the release back…" }));
    await answer(user, "Send it back");
    expect(await release.findByText(/You sent round 1 back\. Publish your corrected draft below/)).toBeTruthy();
    expect(release.queryAllByRole("button")).toEqual([]);

    await user.upload(drafts.getByLabelText(/Draft file/), new File(["corrected"], "HSE-v2.txt"));
    await user.click(drafts.getByRole("button", { name: "Publish this draft" }));
    expect(await release.findByText(/You sent round 1 back and published draft v2/)).toBeTruthy();
    expect(core.calls.filter((call) => call.command === "review_release").map((call) => call.args)).toEqual([
      expect.objectContaining({ sectionId: ids.section.hse, accepted: true }),
      expect.objectContaining({ sectionId: ids.section.hse, accepted: false }),
    ]);
  });

  it("uc_10_a_release_that_does_not_list_its_texts_does_not_say_that_none_is_here", async () => {
    const world = releasedWorld();
    const release = world.sections[ids.section.hse]?.release;
    if (!release) throw new Error("fixture changed");
    Object.assign(release, { change_count: 2, insertions: null });
    await renderApp({ world });
    const panel = within(await screen.findByRole("region", { name: "Release of round 1" }));
    expect(
      panel.getByText(/^Final Polish added 2 insertions to the bid\. This release does not say in which/),
    ).toBeTruthy();
  });

  it("uc_10_an_answer_to_a_release_that_changed_is_refused_in_words", async () => {
    const user = userEvent.setup();
    const world = releasedWorld();
    await renderApp({ world });
    const release = within(await screen.findByRole("region", { name: "Release of round 1" }));
    // Another owner sent it back, and this screen has not heard of it yet.
    world.desk.tender.status = "open";
    await user.click(release.getByRole("button", { name: "Accept the release" }));
    expect(await release.findByText(/Your answer was not saved/)).toBeTruthy();
    expect(await release.findByText(/Round 1 no longer counts, so the bid is open again/)).toBeTruthy();
  });

  it.each([
    ["en", null],
    ["en", "accepted"],
    ["en", "corrected"],
    ["fr", null],
    ["fr", "accepted"],
    ["fr", "corrected"],
  ] as const)("uc_10_the_release_panel_passes_axe_in_%s_with_the_answer_%s", async (language, review) => {
    const world = releasedWorld();
    const own = world.sections[ids.section.hse]?.release;
    if (!own) throw new Error("fixture changed");
    own.review = review;
    if (review === "corrected") world.desk.tender.status = "open";
    const { missingKeys } = await renderApp({ world, language });
    expect(screen.getByRole("heading", { name: /^(Release of round|Diffusion du tour) 1$/ })).toBeTruthy();
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });

  it("wipes_this_pcs_heritage_index_from_the_window_header", async () => {
    const user = userEvent.setup();
    await renderApp({ world: leadWorld() });
    await screen.findByRole("heading", { level: 1, name: "HSE section" });
    await user.click(screen.getByText("Wipe this PC's index of past bids"));
    await user.type(screen.getByLabelText("Type WIPE to confirm"), "WIPE");
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    expect(await screen.findByText("The index of past bids on this PC is empty.")).toBeTruthy();
  });

  it("hides the section alert panel when this key has no alerts", async () => {
    const world = leadWorld();
    world.sectionAlerts = [];
    await renderApp({ world });
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
    expect(screen.queryByText("Alerts for this section")).toBeNull();
  });

  it("fr_82_a_department_lead_sees_only_their_own_requirements", async () => {
    await renderApp({ world: leadWorld() });
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
    const list = screen.getByRole("region", { name: "Your requirements" });
    expect(list.textContent).toContain("valid ISO 45001 certificate");
    expect(list.textContent).not.toContain("ISO 9001");
    expect(list.textContent).not.toContain("Nigerian naira");
  });

  it("a_department_lead_lands_on_their_own_section_and_sees_only_its_requirements", async () => {
    await renderApp({ world: leadWorld() });
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
    const list = screen.getByRole("region", { name: "Your requirements" });
    expect(list.textContent).toContain("valid ISO 45001 certificate");
    expect(list.textContent).toContain("project HSE plan");
    expect(list.textContent).toContain("lost-time injury statistics");
    expect(list.textContent).not.toContain("ISO 9001");
    const nav = screen.getByRole("navigation");
    expect(
      within(nav)
        .getAllByRole("link")
        .map((l) => l.textContent),
    ).toEqual(["My section"]);
  });

  it("a_department_lead_cannot_open_the_authority_desk", async () => {
    const { history } = await renderApp({ world: leadWorld(), path: `/tenders/${ids.tender}/desk` });
    await waitFor(() => expect(history.location.pathname).toBe(`/tenders/${ids.tender}/my-section`));
    expect(screen.queryByRole("region", { name: "Action Bucket" })).toBeNull();
  });

  it("shows each requirement's status and opens its source clause and page in one click", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const source = await screen.findByRole("button", {
      name: "Open clause 6.2.1, page 21 of ITT Volume 1 - Instructions and Requirements.pdf",
    });
    const row = source.closest("li");
    if (!row) throw new Error("source button outside a requirement");
    expect(within(row).getByText("Met")).toBeTruthy();
    expect(within(row).getByText("Mandatory gate")).toBeTruthy();
    await user.click(source);
    expect(core.calls.at(-1)).toEqual({ command: "open_source", args: { docId: ids.doc.itt, page: 21 } });
  });

  it("c_05_a_lead_sees_that_an_expired_certificate_blocks_the_bid_as_the_authority_does", async () => {
    // On 26 Feb 2027 the ISO 45001 certificate, which expired on 31 Jan 2027, counts for nothing.
    await renderApp({ world: leadWorld() });
    const quote = await screen.findByText("The bidder shall hold a valid ISO 45001 certificate.");
    const row = quote.closest("li");
    if (!row) throw new Error("requirement not in a list item");
    expect(within(row).getByText("Stopper")).toBeTruthy();
    expect(row.textContent).toContain("Claimed met, but every attached document has expired");
    expect(row.textContent).toContain("expired 31 Jan 2027");
    expect(row.textContent).not.toContain("expires 31 Jan 2027");
    const plan = screen.getByText("Submit a project HSE plan covering pipeline construction.").closest("li");
    if (!plan) throw new Error("requirement not in a list item");
    expect(within(plan).queryByText("Stopper")).toBeNull();
  });

  it("c_05_the_workspace_shows_the_cores_verdict_even_where_a_date_looks_expired", async () => {
    const world = leadWorld();
    const workspace = world.sections[ids.section.hse];
    const gate = workspace?.readiness.lines[0];
    if (!(workspace && gate?.req_id === ids.req.iso45001)) throw new Error("fixture changed");
    Object.assign(gate, { score: "full", reason: "met_with_evidence", blocks_gate: false });
    Object.assign(workspace.readiness, { basis_points: 8750, band: "intermediate", gate_open: 0 });
    await renderApp({ world });
    const quote = await screen.findByText("The bidder shall hold a valid ISO 45001 certificate.");
    const row = quote.closest("li");
    if (!row) throw new Error("requirement not in a list item");
    expect(row.textContent).toContain("expired 31 Jan 2027");
    expect(within(row).queryByText("Stopper")).toBeNull();
    expect(row.textContent).not.toContain("Claimed met, but every attached document has expired");
    expect(screen.getByText("INTERMEDIATE")).toBeTruthy();
  });

  it("fr_41_a_lead_sees_their_section_blocked_with_the_verdict_the_desk_shows", async () => {
    await renderApp({ world: leadWorld() });
    const heading = await screen.findByRole("heading", { level: 1, name: "HSE section" });
    const header = heading.closest("header");
    if (!header) throw new Error("heading outside the header");
    expect(within(header).getByText("NON-CONFORMING")).toBeTruthy();
    expect(within(header).queryByText("NO-GO")).toBeNull();
  });

  it("gives each requirement status a shape as well as its word and colour", async () => {
    await renderApp({ world: leadWorld() });
    const chip = (quote: string, word: string) => {
      const row = screen.getByText(quote).closest("li");
      if (!row) throw new Error("requirement not in a list item");
      return within(row).getByText(word).querySelector("svg")?.innerHTML;
    };
    await screen.findByRole("region", { name: "Your requirements" });
    const met = chip("Submit a project HSE plan covering pipeline construction.", "Met");
    const partly = chip("State lost-time injury statistics for the last five years.", "Partly met");
    expect(met).toBeTruthy();
    expect(partly).toBeTruthy();
    expect(met).not.toBe(partly);
  });

  it("fr_89_a_lead_sees_the_tender_countdown_in_both_zones", async () => {
    await renderApp({ world: leadWorld() });
    expect(await screen.findByText("12 days 6 hrs left")).toBeTruthy();
    expect(screen.getByText(/^Due Wed, 10 Mar 2027, 16:00 GMT\+1 in Lagos$/)).toBeTruthy();
  });

  it("fr_60_every_external_item_is_labelled_external_with_its_source_jurisdiction_and_date", async () => {
    await renderApp({ world: leadWorld() });
    const external = (await screen.findByText("ISO 45001:2018 clause 6.1 planning guidance")).closest("li");
    if (!external) throw new Error("external item not in a list item");
    expect(within(external).getByText("External")).toBeTruthy();
    expect(external.textContent).toContain("Reference Library");
    expect(external.textContent).toContain("International");
    expect(external.textContent).toContain("effective 12 Mar 2018");
    const own = screen.getByText("HSE plan, Escravos spur line 2025").closest("li");
    if (!own) throw new Error("own-record item not in a list item");
    expect(within(own).queryByText("External")).toBeNull();
    expect(within(own).getByText("Your record")).toBeTruthy();
  });

  it("passes axe and asks for no missing translation, in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ world: leadWorld(), language });
      await screen.findByRole("region", { name: language === "en" ? "Your requirements" : "Vos exigences" });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });

  it("fr_60_fr_94_public_rules_stand_apart_from_our_own_documents_and_nobody_can_attach_them", async () => {
    const user = userEvent.setup();
    await renderApp({ world: { ...leadWorld(), library: SAMPLE_LIBRARY } });
    const search = within(await screen.findByRole("region", { name: "Search past bids" }));
    expect(search.queryByRole("region", { name: "From the Reference Library" })).toBeNull();
    await user.type(search.getByLabelText(/Search past bids/), "ISO 45001");
    await user.click(search.getByRole("button", { name: "Search" }));
    const library = within(await search.findByRole("region", { name: "From the Reference Library" }));
    const [passage, ...others] = library.getAllByRole("listitem");
    expect(others).toEqual([]);
    expect(passage?.textContent).toMatch(
      /^External.*Guide to safety plans \(sample\).*an audit to ISO 45001.*International/,
    );
    expect(library.queryByRole("button")).toBeNull();
    expect(search.getByText("Passages in the Reference Library: 1").closest("[role=status]")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("c_04_and_fr_86_enforce_private_section_then_publish_c_04_heritage_attach_and_missing_item_rules", async () => {
    const user = userEvent.setup();
    await renderApp({ world: leadWorld() });

    expect(await screen.findByText("Private on this PC (not synced)")).toBeTruthy();
    const ltiRow = screen.getByText("State lost-time injury statistics for the last five years.").closest("li");
    if (!ltiRow) throw new Error("LTI row missing");
    await user.click(within(ltiRow).getByRole("button", { name: "Update status" }));
    await user.selectOptions(within(ltiRow).getByLabelText(/Status/), "met");
    await user.click(within(ltiRow).getByRole("button", { name: "Save status" }));
    await waitFor(() =>
      expect(within(ltiRow).getByRole("alert").textContent).toContain("This section is private on this PC"),
    );

    await user.click(screen.getByRole("button", { name: "Publish section to Work Pack" }));
    expect(await screen.findByText("Published to Work Pack")).toBeTruthy();
    await user.click(within(ltiRow).getByRole("button", { name: "Save status" }));
    await waitFor(() => expect(within(ltiRow).queryByLabelText(/Status/)).toBeNull());

    // Search Hybrid Heritage for ISO 45001 and attach the renewed 2030 certificate -> closes HSE's open gate live!
    const heritage = screen.getByRole("region", { name: "Search past bids" });
    await user.type(within(heritage).getByLabelText(/Search past bids/), "ISO 45001");
    await user.click(within(heritage).getByRole("button", { name: "Search" }));
    const renewed = await within(heritage).findByText(/Renewed ISO 45001:2018 Certificate/);
    const hitItem = renewed.closest("li");
    if (!hitItem) throw new Error("heritage hit missing");
    await user.click(within(hitItem).getByRole("button", { name: "Attach to requirement" }));
    expect(await within(heritage).findByText(/The score of your section is up to date/)).toBeTruthy();
    await waitFor(() => {
      const header = screen.getByRole("heading", { level: 1, name: "HSE section" }).closest("header");
      expect(header?.textContent).toContain("PublishedGO");
      expect(header?.textContent).not.toContain("NON-CONFORMING");
    });

    await user.click(within(ltiRow).getByRole("button", { name: "Log missing item" }));
    await user.type(within(ltiRow).getByLabelText(/What document or evidence is missing/), "Duplicate LTI request");
    await user.click(within(ltiRow).getByRole("button", { name: "Add to Action Bucket" }));
    expect(await within(ltiRow).findByText(/already logged/i)).toBeTruthy();

    const hsePlanRow = screen.getByText("Submit a project HSE plan covering pipeline construction.").closest("li");
    if (!hsePlanRow) throw new Error("HSE plan row missing");
    await user.click(within(hsePlanRow).getByRole("button", { name: "Log missing item" }));
    await user.type(
      within(hsePlanRow).getByLabelText(/What document or evidence is missing/),
      "Signed addendum to HSE plan",
    );
    await user.click(within(hsePlanRow).getByRole("button", { name: "Add to Action Bucket" }));
    expect(await within(hsePlanRow).findByText("Added to the Action Bucket.")).toBeTruthy();
  });

  it("saves a status only on request, and gives the focus back to the button that opened the editor", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    await user.click(await screen.findByRole("button", { name: "Publish section to Work Pack" }));
    await screen.findByText("Published to Work Pack");
    const row = screen.getByText("State lost-time injury statistics for the last five years.").closest("li");
    if (!row) throw new Error("LTI row missing");
    const toggle = within(row).getByRole("button", { name: "Update status" });
    await user.click(toggle);
    const save = within(row).getByRole("button", { name: "Save status" });
    expect(save).toHaveProperty("disabled", true);
    await user.selectOptions(within(row).getByLabelText(/Status/), "not_met");
    expect(core.calls.some((call) => call.command === "update_requirement_status")).toBe(false);
    await user.click(save);
    await waitFor(() => expect(within(row).queryByLabelText(/Status/)).toBeNull());
    expect(core.calls.filter((call) => call.command === "update_requirement_status")).toHaveLength(1);
    expect(document.activeElement).toBe(toggle);
  });

  it("shows a status that a sync changed under an open editor, instead of offering the old one back", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    await renderApp({ world });
    const quote = "State lost-time injury statistics for the last five years.";
    const row = (await screen.findByText(quote)).closest("li");
    const requirement = world.sections[ids.section.hse]?.requirements.find((r) => r.quote === quote);
    if (!row || !requirement) throw new Error("LTI row missing");
    await user.click(within(row).getByRole("button", { name: "Update status" }));
    expect(within(row).getByLabelText<HTMLSelectElement>(/Status/).value).toBe("partly_met");
    requirement.status = "not_met";
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    await waitFor(() => expect(within(row).getByLabelText<HTMLSelectElement>(/Status/).value).toBe("not_met"));
    expect(within(row).getByRole("button", { name: "Save status" })).toHaveProperty("disabled", true);
  });

  it("c_19_hashes_a_local_evidence_file_client_side_and_attaches_only_its_sha256", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    await user.click(await screen.findByRole("button", { name: "Publish section to Work Pack" }));
    await screen.findByText("Published to Work Pack");

    const fileInput = screen.getByLabelText("Evidence file");
    const pdf = new File(["renewed iso 45001 bytes"], "ISO45001-2027.pdf", { type: "application/pdf" });
    await user.upload(fileInput, pdf);
    await user.click(screen.getByRole("button", { name: "Attach this file" }));
    expect(await screen.findByText(/The score of your section is up to date/)).toBeTruthy();

    const attachCall = [...core.calls].reverse().find((c) => c.command === "attach_evidence");
    expect(attachCall?.args?.contentHash).toMatch(/^[0-9a-f]{64}$/);
    expect(JSON.stringify(attachCall?.args)).not.toContain("ISO45001-2027.pdf");
  });

  it("fr_106_a_search_claims_no_file_as_ours_before_the_organisation_is_named", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    world.organisationNames = [];
    await renderApp({ world });
    const heritage = within(await screen.findByRole("region", { name: "Search past bids" }));
    const search = async () => {
      await user.click(heritage.getByRole("button", { name: "Search" }));
      await heritage.findAllByText(/^Match /);
    };
    await user.type(heritage.getByLabelText(/Search past bids/), "ISO");
    await search();
    expect(heritage.getAllByText("Owner not known").length).toBeGreaterThan(0);
    expect(heritage.queryByText("Our record")).toBeNull();
    expect(heritage.getByText(/this PC does not have the names of your organisation yet/)).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_16_a_file_that_is_held_back_offers_no_attachment_and_the_refusal_names_the_reason", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    for (const section of world.desk.sections) if (section.section_id === ids.section.hse) section.status = "published";
    recomputeWorldReadiness(world);
    const hit = world.heritageCorpus.hse.find((one) => one.title.startsWith("Renewed ISO 45001"));
    if (!hit) throw new Error("fixture changed");
    await renderApp({ world });
    const heritage = within(await screen.findByRole("region", { name: "Search past bids" }));
    await user.type(heritage.getByLabelText(/Search past bids/), "ISO 45001");
    await user.click(heritage.getByRole("button", { name: "Search" }));
    const row = within((await heritage.findByText(hit.title)).closest("li") as HTMLElement);
    // The Authority entered the names of the organisation after the search.
    const warnings = { flags: ["past_client_material"], other_clients: ["Okpai Power"] };
    Object.assign(hit, { ...warnings, is_held: true, is_file_held: true });
    await user.click(row.getByRole("button", { name: "Attach to requirement" }));
    expect(await heritage.findByText(/^This file was not attached, because KotevIQ holds it back/)).toBeTruthy();
    await user.click(heritage.getByRole("button", { name: "Search" }));
    expect(await row.findByText("Material of another client")).toBeTruthy();
    expect(row.getByText("Names another client: Okpai Power")).toBeTruthy();
    expect(row.queryByRole("button", { name: "Attach to requirement" })).toBeNull();

    // A list of references names clients, and whoever attaches it means to show them.
    Object.assign(hit, { flags: [], is_file_held: false });
    await user.click(heritage.getByRole("button", { name: "Search" }));
    expect(await row.findByText(/Its file can still be evidence/)).toBeTruthy();
    expect(row.getByRole("button", { name: "Attach to requirement" })).toBeTruthy();
  });

  it("fr_105_rates_heritage_matches_useful_forgotten_useful_known_and_not_useful", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const heritage = await screen.findByRole("region", { name: "Search past bids" });
    await user.type(within(heritage).getByLabelText(/Search past bids/), "ISO 45001");
    await user.click(within(heritage).getByRole("button", { name: "Search" }));
    const renewed = await within(heritage).findByText(/Renewed ISO 45001:2018 Certificate/);
    const hitItem = renewed.closest("li");
    if (!hitItem) throw new Error("heritage hit missing");

    const forgottenBtn = within(hitItem).getByRole("button", { name: "Useful & forgotten" });
    await user.click(forgottenBtn);
    expect(await within(heritage).findByText("Your rating was saved.")).toBeTruthy();
    const rateCall = [...core.calls].reverse().find((c) => c.command === "rate_heritage_match");
    expect(rateCall?.args?.useful).toBe(true);
    expect(rateCall?.args?.forgotten).toBe(true);

    await user.click(within(hitItem).getByRole("button", { name: "Useful & known" }));
    expect([...core.calls].reverse().find((c) => c.command === "rate_heritage_match")?.args?.forgotten).toBe(false);
    await user.click(within(hitItem).getByRole("button", { name: "Not useful" }));
    expect([...core.calls].reverse().find((c) => c.command === "rate_heritage_match")?.args?.useful).toBe(false);
  });

  it("c_13_fr_60_redacts_preview_blocks_never_send_and_generates_external_online_draft", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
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

    const { core } = await renderApp({ world });
    const panel = await screen.findByRole("region", { name: /Draft online/ });
    expect(within(panel).getByText("Ready")).toBeTruthy();

    await user.selectOptions(within(panel).getByLabelText("Why draft online"), "flawed_local");
    const priorInput = within(panel).getByLabelText(/Draft to correct or replace/);
    await user.type(priorInput, "Our confidential pricing schedule is USD 2,500,000 from C:\\bids\\draft.docx");
    await user.click(within(panel).getByRole("button", { name: "Show what would be sent" }));
    expect(await within(panel).findByText(/which must not be sent/)).toBeTruthy();
    expect(within(panel).queryByRole("button", { name: "Send it and get a draft" })).toBeNull();

    await user.clear(priorInput);
    await user.type(priorInput, "Draft from C:\\bids\\hse.docx by lead@example.com for $250,000");
    await user.click(within(panel).getByRole("button", { name: "Show what would be sent" }));
    expect(await within(panel).findByText(/Passages removed: 3/)).toBeTruthy();
    expect(within(panel).getByText(/\[REDACTED:PATH\]/)).toBeTruthy();
    expect(within(panel).getByText(/\[REDACTED:EMAIL\]/)).toBeTruthy();
    expect(within(panel).getByText(/\[REDACTED:AMOUNT\]/)).toBeTruthy();

    const generateBtn = within(panel).getByRole("button", { name: "Send it and get a draft" });
    expect(generateBtn).toHaveProperty("disabled", true);
    await user.click(within(panel).getByLabelText(/I read the text above/));
    expect(generateBtn).toHaveProperty("disabled", false);

    await user.click(generateBtn);
    expect(await within(panel).findByText("External draft")).toBeTruthy();
    expect(within(panel).getByText(/Check every statement against your own records/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "generate_online_draft")).toBe(true);
    await expectNoAxeViolations();
  });

  it("fr_86_c_11_publishes_downloads_and_syncs_encrypted_section_drafts_in_workpack", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const panel = await screen.findByRole("region", { name: /Drafts of this section/ });

    expect(within(panel).getByRole("button", { name: "Publish this draft" })).toHaveProperty("disabled", true);
    await user.click(screen.getByRole("button", { name: "Publish section to Work Pack" }));
    await screen.findByText("Published to Work Pack");

    const fileInput = within(panel).getByLabelText(/Draft file/);
    const draftFile = new File(["HSE Plan Draft v1 for coastal pipeline"], "HSE-Plan-v1.txt", { type: "text/plain" });
    await user.upload(fileInput, draftFile);
    await user.click(within(panel).getByRole("button", { name: "Publish this draft" }));

    expect(await within(panel).findByText(/Draft 1 is published/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "publish_section_version")).toBe(true);

    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    expect(await screen.findByText(/^Synced:/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "sync_workpack")).toBe(true);

    await user.click(within(panel).getByRole("button", { name: "Download draft" }));
    expect(await within(panel).findByText(/Draft 1 was downloaded and is unchanged/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "download_section_version")).toBe(true);

    const pdfDraft = new File([new Uint8Array([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x37])], "HSE-v2.pdf", {
      type: "application/pdf",
    });
    await user.upload(fileInput, pdfDraft);
    await user.click(within(panel).getByRole("button", { name: "Publish this draft" }));
    expect(await within(panel).findByText(/Draft 2 is published/)).toBeTruthy();
    const firstDlButton = within(panel).getAllByRole("button", { name: "Download draft" })[0];
    if (!firstDlButton) throw new Error("expected download button");
    await user.click(firstDlButton);
    expect(await within(panel).findByText(/Draft 2 was downloaded and is unchanged/)).toBeTruthy();

    const emptyDraft = new File([], "empty.txt", { type: "text/plain" });
    await user.upload(fileInput, emptyDraft);
    await user.click(within(panel).getByRole("button", { name: "Publish this draft" }));
    expect(await within(panel).findByText(/The file is empty or larger than 4 MB/)).toBeTruthy();
    await expectNoAxeViolations();
  });

  /** The HSE lead also owns Finance. */
  function twoSections() {
    const world = leadWorld();
    const finance = world.desk.sections.find((sec) => sec.department === "finance");
    if (!finance) throw new Error("fixture changed");
    finance.owner_key_id = ids.key.hse;
    return world;
  }

  it("c_11_someone_with_two_sections_switches_between_them_and_each_command_names_its_section", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: twoSections() });
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
    const choice = screen.getByRole("combobox", { name: "Your sections" });
    expect(within(choice).getAllByRole("option")).toHaveLength(2);

    await user.selectOptions(choice, "Finance");
    expect(await screen.findByRole("heading", { level: 1, name: "Finance section" })).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "Your sections" }));
    const list = screen.getByRole("region", { name: "Your requirements" });
    expect(list.textContent).not.toContain("valid ISO 45001 certificate");

    await user.click(screen.getByRole("button", { name: "Publish section to Work Pack" }));
    await waitFor(() =>
      expect(core.calls.find((call) => call.command === "set_section_publishable")?.args).toMatchObject({
        sectionId: ids.section.finance,
      }),
    );
    await expectNoAxeViolations();
  });

  it("finds_a_requirement_in_a_long_section_and_keeps_it_on_show_while_it_is_answered", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    addRequirements(world, 60);
    await renderApp({ world });
    const list = await screen.findByRole("region", { name: "Your requirements" });
    const rows = () => within(list).getAllByRole("button", { name: "Update status" }).length;
    // Every requirement, the open gates included, is in the list until someone narrows it.
    expect(within(list).getByRole("combobox", { name: "Show" })).toHaveProperty("value", "all");
    expect(rows()).toBe(25);

    await user.selectOptions(within(list).getByRole("combobox", { name: "Show" }), "met");
    const met = within(list).queryAllByRole("button", { name: "Update status" }).length;
    await user.selectOptions(within(list).getByRole("combobox", { name: "Show" }), "open");
    await user.click(within(list).getByRole("button", { name: "Show all" }));
    const open = rows();
    // Marked Met, but its evidence expired, so its gate is open.
    expect(within(list).getByText("The bidder shall hold a valid ISO 45001 certificate.")).toBeTruthy();
    await user.selectOptions(within(list).getByRole("combobox", { name: "Show" }), "all");
    await user.click(within(list).getByRole("button", { name: "Show all" }));
    expect(rows()).toBe(open + met);

    await user.type(within(list).getByLabelText("Search clause or text"), "record number 33.");
    expect(rows()).toBe(1);
    await user.clear(within(list).getByLabelText("Search clause or text"));
    await user.type(within(list).getByLabelText("Search clause or text"), "nothing like this");
    expect(within(list).getByText("No requirement matches. Change the filter or the search.")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("a_clause_that_an_addendum_adds_is_still_to_do_in_a_list_that_was_narrowed_before", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    addRequirements(world, 12);
    await renderApp({ world });
    const list = within(await screen.findByRole("region", { name: "Your requirements" }));
    await user.selectOptions(list.getByRole("combobox", { name: "Show" }), "open");
    const model = world.desk.requirements.find((r) => r.req_id === ids.req.iso45001);
    if (!model) throw new Error("fixture changed");
    const quote = "The bidder shall name a safety officer.";
    const added = { ...structuredClone(model), req_id: "01900000-0000-7000-8000-fffe00000001", quote };
    world.desk.requirements.push(added);
    recomputeWorldReadiness(world);
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    expect(await list.findByText(quote)).toBeTruthy();
  });

  it("fr_03_a_lead_without_a_section_is_told_who_can_give_them_one", async () => {
    const world = leadWorld();
    for (const sec of world.desk.sections) {
      if (sec.owner_key_id === ids.key.hse) sec.owner_key_id = ids.key.authority;
    }
    await renderApp({ world });
    expect(await screen.findByRole("heading", { level: 1, name: "You have no section in this tender" })).toBeTruthy();
    expect(screen.getByText(/Ask the Authority or the Bid Manager/)).toBeTruthy();
    await expectNoAxeViolations();
  });
});
