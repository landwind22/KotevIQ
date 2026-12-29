import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, type MemoryWorld, releaseSampleBid, sampleWorld } from "../../bindings/memory";
import { addRequirements, expectNoAxeViolations, renderApp } from "../../test/render";

const DESK = `/tenders/${ids.tender}/desk`;
const HOUR = 3_600_000;

function sectionRow(name: string) {
  const table = screen.getByRole("table", { name: /readiness by section/i });
  const header = within(table).getByRole("rowheader", { name: new RegExp(`^${name}`) });
  const row = header.closest("tr");
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

const tile = (label: string) => {
  const term = screen.getByText(label, { selector: "dt" });
  const value = term.nextElementSibling;
  if (!(value instanceof HTMLElement)) throw new Error(`no value for ${label}`);
  return value;
};

/** A tender every section of which is GO, except one unmet pass/fail gate in Core Technical. */
function goButForOneGate(): MemoryWorld {
  const world = sampleWorld();
  const r = world.desk.readiness;
  r.basis_points = 9_950;
  r.others_basis_points = 10_000;
  r.band = "go";
  for (const s of r.sections) {
    s.basis_points = s.basis_points === null ? null : 10_000;
    s.others_basis_points = s.basis_points;
    s.band = s.basis_points === null ? null : "go";
    s.gate_open = 0;
    s.lines = s.lines.map((l) => ({ ...l, score: "full", reason: "met_with_evidence", blocks_gate: false }));
  }
  const core = r.sections[3];
  if (!core?.lines[2]) throw new Error("fixture changed");
  core.basis_points = 9_900;
  core.gate_open = 1;
  core.lines[2] = { ...core.lines[2], score: "half", reason: "partly_met", blocks_gate: true };
  return world;
}

describe("Authority Desk home", () => {
  it("n_04_the_authority_desk_shows_the_countdown", async () => {
    await renderApp({ path: DESK });
    expect(screen.getByText("12 days 6 hrs left")).toBeTruthy();
    expect(screen.getByText(/^Due Wed, 10 Mar 2027, 16:00 GMT\+1 in Lagos$/)).toBeTruthy();
  });

  it("fr_89_shows_a_one_line_countdown_in_the_tender_zone_and_the_users_zone", async () => {
    await renderApp({ path: DESK });
    expect(screen.getByText("12 days 6 hrs left")).toBeTruthy();
    // 15:00 UTC is 16:00 in Lagos and 15:00 in London; the test runs in Kiritimati (UTC+14).
    expect(screen.getByText(/^Due Wed, 10 Mar 2027, 16:00 GMT\+1 in Lagos$/)).toBeTruthy();
    expect(screen.getByText("15:00 GMT where you are (London)")).toBeTruthy();
    expect(screen.queryByText(/05:00/)).toBeNull();
  });

  it("fr_89_never_rounds_the_final_24_hours_to_one_day", async () => {
    const deadline = Date.parse("2027-03-10T15:00:00Z");
    await renderApp({ path: DESK, now: deadline - 23 * HOUR - 59 * 60_000 });
    expect(screen.getByText("23 hrs 59 mins left")).toBeTruthy();
    expect(screen.queryByText(/\b1 day/)).toBeNull();
  });

  it("fr_89_names_the_final_24_hours_in_words_not_only_in_colour", async () => {
    const deadline = Date.parse("2027-03-10T15:00:00Z");
    const { unmount } = await renderApp({ path: DESK, now: deadline - 23 * HOUR });
    expect(screen.getByText("Final 24 hours")).toBeTruthy();
    unmount();
    await renderApp({ path: DESK });
    expect(screen.queryByText("Final 24 hours")).toBeNull();
  });

  it("says when the deadline has passed", async () => {
    await renderApp({ path: DESK, now: Date.parse("2027-03-10T17:30:00Z") });
    expect(screen.getByText("Deadline passed 2 hrs 30 mins ago")).toBeTruthy();
  });

  it("fr_89_counts_a_deadline_passed_days_ago_in_days_in_both_languages", async () => {
    const now = Date.parse("2027-03-12T18:10:00Z");
    const { unmount } = await renderApp({ path: DESK, now });
    expect(screen.getByText("Deadline passed 2 days 3 hrs ago")).toBeTruthy();
    unmount();
    await renderApp({ path: DESK, now, language: "fr" });
    expect(screen.getByText("Échéance dépassée de 2 jours 3 h")).toBeTruthy();
  });

  it("c_06_says_plainly_when_the_deadline_is_not_confirmed", async () => {
    const world = sampleWorld();
    world.desk.tender.status = "draft";
    world.desk.tender.confirmed = null;
    await renderApp({ world, path: DESK });
    expect(screen.getByText("The Authority has not confirmed the deadline yet")).toBeTruthy();
    expect(screen.queryByText(/left$/)).toBeNull();
  });

  it("fr_41_blocked_is_impossible_to_miss_and_names_each_unmet_gate", async () => {
    await renderApp({ path: DESK });
    const banner = screen.getByRole("region", { name: "NON-CONFORMING" });
    expect(banner.textContent).toContain("Open mandatory gates: 2");
    // Who owns each gate is on the banner, above the fold, not two panels down.
    expect(banner.textContent).toContain(
      "HSE, Tunde Bakare Clause 6.2.1, page 21: The bidder shall hold a valid ISO 45001",
    );
    expect(banner.textContent).toContain("Nigerian Content Plan");
    expect(within(tile("Readiness without the gates")).getByText("NON-CONFORMING")).toBeTruthy();
    expect(within(tile("Open mandatory gates")).getByText("2")).toBeTruthy();
  });

  it("fr_41_an_open_gate_outranks_a_go_score", async () => {
    await renderApp({ world: goButForOneGate(), path: DESK });
    expect(screen.getByRole("region", { name: "NON-CONFORMING" })).toBeTruthy();
    expect(within(tile("Readiness without the gates")).getByText("NON-CONFORMING")).toBeTruthy();
    expect(within(tile("Readiness without the gates")).queryByText("GO")).toBeNull();
    const core = sectionRow("Core Technical");
    expect(within(core).getByText("NON-CONFORMING")).toBeTruthy();
    expect(within(core).queryByText("GO")).toBeNull();
    expect(within(sectionRow("HSE")).getByText("GO")).toBeTruthy();
  });

  it("shows no blocked banner when every gate is met", async () => {
    const world = goButForOneGate();
    const core = world.desk.readiness.sections[3];
    if (!core?.lines[2]) throw new Error("fixture changed");
    core.gate_open = 0;
    core.basis_points = 10_000;
    core.lines[2] = { ...core.lines[2], score: "full", reason: "met_with_evidence", blocks_gate: false };
    world.desk.readiness.blocked = false;
    world.desk.readiness.ready = true;
    world.desk.readiness.grade = "preferred";
    await renderApp({ world, path: DESK });
    expect(screen.queryByRole("region", { name: "NON-CONFORMING" })).toBeNull();
    expect(within(tile("Readiness without the gates")).getByText("GO, preferred")).toBeTruthy();
  });

  it("fr_40_shows_the_band_the_core_sent_and_rounds_the_score_down", async () => {
    const world = sampleWorld();
    const qaqc = world.desk.readiness.sections[0];
    if (!qaqc) throw new Error("fixture changed");
    qaqc.basis_points = 7_999;
    qaqc.others_basis_points = 7_999;
    qaqc.band = "intermediate";
    await renderApp({ world, path: DESK });
    const row = sectionRow("QA/QC");
    expect(within(row).getByRole("button").textContent).toBe("79%");
    expect(within(row).getByText("INTERMEDIATE")).toBeTruthy();
    expect(within(row).queryByText("GO")).toBeNull();
  });

  it("fr_40_a_section_with_nothing_to_score_has_no_band", async () => {
    await renderApp({ path: DESK });
    const finance = sectionRow("Finance");
    expect(within(finance).getByText("Not scored")).toBeTruthy();
    expect(within(finance).queryByText(/^(GO|INTERMEDIATE|NO-GO)$/)).toBeNull();
  });

  it("flags in words a section with no requirements, as a risk, in both languages", async () => {
    const { unmount } = await renderApp({ path: DESK });
    expect(within(sectionRow("Finance")).getByText("No requirements assigned")).toBeTruthy();
    expect(within(sectionRow("HSE")).queryByText("No requirements assigned")).toBeNull();
    unmount();
    await renderApp({ path: DESK, language: "fr" });
    const flag = screen.getByText("Aucune exigence affectée");
    expect(flag.closest("tr")?.querySelector("th")?.textContent).toMatch(/^Finances/);
  });

  it("fr_15_the_bid_manager_marks_a_missing_item_as_asked_for_and_cannot_waive_it", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, role: "bid_manager" };
    await renderApp({ world, path: DESK });
    const bucket = within(await screen.findByRole("region", { name: "Action Bucket" }));
    expect(bucket.queryByRole("button", { name: /^Waive/ })).toBeNull();
    const [button] = bucket.getAllByRole("button", { name: /^Mark as asked for/ });
    const row = button?.closest("li");
    if (!button || !row) throw new Error("fixture changed");
    expect(row.textContent).toContain(", Open");
    await user.click(button);
    await waitFor(() => expect(row.textContent).toContain(", Requested"));
    expect(within(row).queryByRole("button")).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(row));
  });

  it("fr_15_the_authority_waives_a_missing_item_with_a_reason_and_the_gate_stays_open", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: DESK });
    const bucket = within(await screen.findByRole("region", { name: "Action Bucket" }));
    const gates = tile("Open mandatory gates");
    const [button] = bucket.getAllByRole("button", { name: /^Waive: / });
    if (!button) throw new Error("fixture changed");
    const brief = button.getAttribute("aria-label")?.replace("Waive: ", "") ?? "";
    await user.click(button);
    await user.click(bucket.getByRole("button", { name: "Waive this item" }));
    expect(core.calls.some((call) => call.command === "waive_missing_item")).toBe(false);
    await user.type(bucket.getByLabelText("Why the bid can go without it"), "The buyer accepts a letter");
    await expectNoAxeViolations();
    await user.click(bucket.getByRole("button", { name: "Waive this item" }));
    expect(await bucket.findByText(`Waived: ${brief}`)).toBeTruthy();
    await waitFor(() => expect(bucket.queryByRole("button", { name: `Waive: ${brief}` })).toBeNull());
    expect(document.activeElement?.textContent).toContain(`Waived: ${brief}`);
    expect(tile("Open mandatory gates")).toBe(gates);
    expect(core.calls.find((call) => call.command === "waive_missing_item")?.args).toMatchObject({
      reason: "The buyer accepts a letter",
    });
  });

  it("fr_15_a_change_that_the_core_refuses_is_said_once_for_the_whole_bucket", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ world, path: DESK });
    const bucket = within(await screen.findByRole("region", { name: "Action Bucket" }));
    const [button] = bucket.getAllByRole("button", { name: /^Mark as asked for/ });
    if (!button) throw new Error("fixture changed");
    // Another PC closed the items, and this screen has not heard of it yet.
    world.desk.missing_items = [];
    await user.click(button);
    expect((await bucket.findByRole("alert")).textContent).toBe("Your change was not saved. Sync, then try again.");
  });

  /** HSE and Finance sent round 1 back, and only Finance has published again. */
  function sentBackWorld() {
    const world = sampleWorld();
    releaseSampleBid(world);
    world.desk.tender.status = "open";
    const answers = new Map(world.desk.release?.sections.map((s) => [s.department, s]));
    const [hse, finance] = [answers.get("hse"), answers.get("finance")];
    if (!hse || !finance) throw new Error("fixture changed");
    hse.review = "corrected";
    Object.assign(finance, { review: "corrected", new_draft: true });
    return world;
  }

  it.each([
    ["en", /^Round 1 was sent back by .*HSE/, /^No new draft yet from HSE\./],
    ["fr", /^Le tour 1 a été renvoyé par .*HSE/, /^Pas encore de nouveau brouillon de HSE\./],
  ] as const)(
    "uc_10_the_desk_says_who_sent_a_release_back_and_whose_new_draft_is_missing_in_%s",
    async (language, sentBack, waiting) => {
      const { missingKeys } = await renderApp({ world: sentBackWorld(), path: DESK, language });
      expect(screen.getByText(sentBack)).toBeTruthy();
      expect(screen.getByText(waiting)).toBeTruthy();
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
    },
  );

  it("uc_10_the_desk_says_nothing_while_the_release_stands", async () => {
    const world = sampleWorld();
    releaseSampleBid(world);
    await renderApp({ world, path: DESK });
    expect(screen.queryByText(/was sent back/)).toBeNull();
  });

  it("fr_42_a_percentage_opens_the_requirements_behind_it_unmet_gates_first", async () => {
    const user = userEvent.setup();
    await renderApp({ path: DESK });
    await user.click(screen.getByRole("button", { name: "HSE 62%: show the requirements behind this score" }));
    const dialog = screen.getByRole("dialog", { name: "Why HSE scored 62%" });
    const rows = within(dialog).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getAllByRole("cell")[0]?.textContent)).toEqual([
      "Open mandatory gateClause 6.2.1, page 21The bidder shall hold a valid ISO 45001 certificate.",
      "Clause 6.3.2, page 23State lost-time injury statistics for the last five years.",
      "Clause 6.2.3, page 22Submit a project HSE plan covering pipeline construction.",
    ]);
    const gate = rows[0];
    if (!gate) throw new Error("no rows");
    expect(gate.textContent).toContain("Claimed met, but every attached document has expired");
    expect(gate.textContent).toContain("expired 31 Jan 2027");
    await expectNoAxeViolations();
  });

  it("fr_42_explains_an_unscored_section", async () => {
    const user = userEvent.setup();
    await renderApp({ path: DESK });
    await user.click(
      screen.getByRole("button", { name: "Finance Not scored: show the requirements behind this score" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Why Finance has no score" });
    expect(dialog.textContent).toContain("No requirements are assigned to this section yet");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("works by keyboard: the explanation opens with Enter and Escape returns focus", async () => {
    const user = userEvent.setup();
    await renderApp({ path: DESK });
    const trigger = screen.getByRole("button", { name: "HSE 62%: show the requirements behind this score" });
    while (document.activeElement !== trigger) {
      await user.tab();
      if (document.activeElement === document.body) throw new Error("tabbed past every control without reaching HSE");
    }
    await user.keyboard("{Enter}");
    const dialog = screen.getByRole("dialog", { name: "Why HSE scored 62%" });
    expect(dialog.contains(document.activeElement)).toBe(true);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it("fr_33_the_action_bucket_groups_open_items_by_owner_blockers_first", async () => {
    await renderApp({ path: DESK });
    const bucket = screen.getByRole("region", { name: "Action Bucket" });
    const groups = within(bucket).getAllByRole("heading", { level: 3 });
    expect(groups.map((g) => g.textContent)).toEqual([
      "Tunde Bakare, HSEItems: 2",
      "Zainab Musa, Legal, HR and National ContentItems: 1",
      "Adaeze Nwosu, QA/QCItems: 1",
      "Funmi Adeyemi, FinanceItems: 1",
    ]);
    const tunde = groups[0]?.nextElementSibling;
    if (!(tunde instanceof HTMLElement)) throw new Error("no items under the first owner");
    const items = within(tunde).getAllByRole("listitem");
    expect(items[0]?.textContent).toMatch(/^StopperRenewed ISO 45001 certificate/);
    expect(items[0]?.textContent).toContain("on the score of all requirements");
    expect(items[1]?.textContent).toMatch(/^Signed LTI statistics/);
    expect(bucket.textContent).not.toContain("HSE plan signed by the HSE manager");
  });

  it("says when the core computed the verdict, in the user's zone", async () => {
    const overall = () =>
      screen.getByText("Readiness without the gates", { selector: "dt" }).closest("div") ?? document.body;
    const { unmount } = await renderApp({ path: DESK });
    expect(within(overall()).getByText("Computed 08:55")).toBeTruthy();
    unmount();
    await renderApp({ path: DESK, now: Date.parse("2027-03-02T09:00:00Z") });
    expect(within(overall()).getByText("Computed 26 Feb, 08:55")).toBeTruthy();
  });

  it("fr_42_each_tile_number_takes_the_user_to_its_inputs", async () => {
    const user = userEvent.setup();
    await renderApp({ path: DESK });
    const goes = async (name: string, region: string) => {
      await user.click(screen.getByRole("button", { name }));
      expect(document.activeElement).toBe(screen.getByRole("region", { name: region }));
    };
    await goes("Readiness without the gates 83%: show the sections behind it", "Readiness by section");
    await goes("Open mandatory gates 2: show each gate", "NON-CONFORMING");
    await goes("Missing documents 5: show who owns each one", "Action Bucket");
    await goes("Sections published 2 of 5: show each section's status", "Readiness by section");
  });

  const bucketAt = async (now: string, world = sampleWorld()) => {
    const { unmount } = await renderApp({ path: DESK, world, now: Date.parse(now) });
    const text = screen.getByRole("region", { name: "Action Bucket" }).textContent;
    unmount();
    return text ?? "";
  };

  it("fr_33_every_open_item_is_due_on_the_deadline_of_the_client_and_the_bucket_says_so_once", async () => {
    // 16:00 in Lagos is 15:00 UTC. From that minute on nobody can hand anything in.
    const due = /Everything here is due by the client’s submission deadline: Wed.* 10 Mar 2027.* 16:00/g;
    const late = /Everything here was due by the client’s submission deadline: Wed.* 10 Mar 2027.* 16:00/g;
    for (const now of ["2027-03-02T09:00:00Z", "2027-03-10T14:59:00Z"]) {
      expect((await bucketAt(now)).match(due), now).toHaveLength(1);
    }
    const passed = await bucketAt("2027-03-10T15:00:00Z");
    expect(passed.match(late)).toHaveLength(1);
    expect(passed).not.toMatch(due);
  });

  it("fr_33_a_bid_that_has_gone_out_or_was_dropped_has_nothing_due", async () => {
    const released = sampleWorld();
    released.desk.tender.status = "approved";
    const nothingDue = "This bid has gone out or is closed, so nothing here is due any more.";
    const afterwards = await bucketAt("2027-03-10T15:00:00Z", released);
    expect(afterwards).toContain(nothingDue);
    expect(afterwards).not.toContain("Everything here");
    // The Authority may drop a tender before anyone has confirmed its deadline.
    const dropped = sampleWorld();
    dropped.desk.tender.status = "closed";
    dropped.desk.tender.confirmed = null;
    expect(await bucketAt("2027-03-02T09:00:00Z", dropped)).toContain(nothingDue);
  });

  it("fr_33_a_missing_item_goes_with_the_clause_that_an_addendum_withdraws", async () => {
    const world = sampleWorld();
    const item = world.desk.missing_items.find((open) => open.req_id === ids.req.iso45001);
    if (!item) throw new Error("the sample has no such item");
    expect(await bucketAt("2027-03-02T09:00:00Z")).toContain(item.brief);
    world.desk.requirements = world.desk.requirements.map((req) =>
      req.req_id === item.req_id ? { ...req, superseded: "withdrawn" } : req,
    );
    expect(await bucketAt("2027-03-02T09:00:00Z", world)).not.toContain(item.brief);
  });

  it("fr_33_names_no_date_before_the_deadline_is_confirmed", async () => {
    const world = sampleWorld();
    world.desk.tender.confirmed = null;
    await renderApp({ path: DESK, world });
    const bucket = screen.getByRole("region", { name: "Action Bucket" });
    expect(bucket.textContent).toContain("Nobody has confirmed it yet.");
    expect(bucket.textContent).not.toMatch(/\d Mar/);
  });

  it("passes axe and asks for no missing translation, in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: DESK, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });

  it("fr_33_surfaces_unmet_mandatory_requirements_even_when_no_missing_item_is_logged", async () => {
    const world = sampleWorld();
    world.desk.missing_items = [];
    await renderApp({ world, path: DESK });
    const bucket = screen.getByRole("region", { name: "Action Bucket" });
    expect(bucket.textContent).not.toContain("Nothing is missing.");
    expect(bucket.textContent).toContain("The bidder shall hold a valid ISO 45001 certificate.");
    expect(bucket.textContent).toContain("Unmet requirement");
  });

  it("fr_33_keeps_every_owner_in_reach_when_one_owner_misses_dozens_of_items", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    addRequirements(world, 40);
    await renderApp({ path: DESK, world });
    const bucket = await screen.findByRole("region", { name: "Action Bucket" });
    expect(within(bucket).getAllByText(/safety record number/).length).toBeLessThanOrEqual(5);
    await user.click(within(bucket).getByRole("button", { name: "Show all" }));
    expect(within(bucket).getAllByText(/safety record number/)).toHaveLength(40);
    await expectNoAxeViolations();
  });

  it("renders the countdown in French with French time formats", async () => {
    await renderApp({ path: DESK, language: "fr" });
    expect(screen.getByText("Encore 12 jours 6 h")).toBeTruthy();
    expect(screen.getByText(/^Échéance mer\. 10 mars 2027.* 16:00 .* à Lagos$/)).toBeTruthy();
    expect(screen.getByText(/chez vous \(Londres\)$/)).toBeTruthy();
  });

  it("lets authority inspect and download published department drafts from the section drawer", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: DESK });
    expect(within(sectionRow("QA/QC")).getByText(/1 draft/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "QA/QC 87%: show the requirements behind this score" }));
    const dialog = screen.getByRole("dialog", { name: "Why QA/QC scored 87%" });
    expect(within(dialog).getByText("Published drafts")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Download draft" }));
    expect(await within(dialog).findByText(/Draft 1 was downloaded and is unchanged/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "download_section_version")).toBe(true);
    await expectNoAxeViolations();
  });
});
