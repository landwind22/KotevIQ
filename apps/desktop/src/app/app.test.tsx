import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ids, sampleWorld } from "../bindings/memory";
import { QUIET_PASS } from "../bindings/sample-data";
import { buildScenarioWorld } from "../bindings/sample-scenarios";
import { startLanguage } from "../shared/i18n";
import { APPROVED_PRIVACY_WORDING } from "../shared/privacy";
import { COLD, expectNoAxeViolations, renderApp } from "../test/render";
import { SCREENS_BY_ROLE } from "./screens";

const at = (screenPath: string) => `/tenders/${ids.tender}/${screenPath}`;

describe("App shell", () => {
  it("sends the authority to the desk of the current tender", async () => {
    const { history } = await renderApp();
    await waitFor(() => expect(history.location.pathname).toBe(at("desk")));
  });

  it.each([
    ["readiness", "Readiness detail"],
    ["final-polish", "Final Polish"],
    ["alerts", "Alerts and reminders"],
    ["operations", "Operations"],
    ["pilot-metrics", "Pilot metrics"],
  ])("routes %s to its built screen with its heading and zero axe violations", async (path, heading) => {
    const { missingKeys } = await renderApp({ path: at(path) });
    expect(await screen.findByRole("heading", { level: 1, name: heading })).toBeTruthy();
    expect(missingKeys).toEqual([]);
    await expectNoAxeViolations();
  });

  it("surfaces N-19 clock skew, N-17 sync integrity, and unchecked succession alerts in the header", async () => {
    const world = sampleWorld();
    world.sync.last_pass = {
      ...QUIET_PASS,
      sync_end: "stopped",
      n_17: true,
      left_out: true,
      n_19: true,
      succession_unchecked: 2,
      failure: { code: "denied", message: "refused" },
      n_17_objects: ["directory/4.json"],
    };
    await renderApp({ world, path: at("desk") });
    const alert = await screen.findByRole("alert", { name: "Sync and clock warnings" });
    expect(alert.textContent).toContain("The clock of this PC looks more than 10 minutes wrong");
    expect(alert.textContent).toContain("The last sync left out directory/4.json, which failed a check");
    expect(alert.textContent).toContain("Changes of the Authority's PC still to check: 2");
    expect(alert.textContent).toContain("The last sync did not finish (denied).");
  });

  it("adr_0096_changes_of_a_newer_version_ask_for_an_update_and_not_for_the_authority", async () => {
    const world = sampleWorld();
    world.sync.last_pass = { ...QUIET_PASS, from_a_newer_app: 3 };
    await renderApp({ world, path: at("alerts") });
    const alert = await screen.findByRole("alert", { name: "Sync and clock warnings" });
    expect(alert.textContent).toContain("Changes from a newer version of KotevIQ that this PC cannot read: 3. Update");
    expect(alert.textContent).not.toContain("failed a check");
    expect(await screen.findByText("Update KotevIQ to read 3 more")).toBeTruthy();
    expect(screen.queryByText("Everything passed its checks")).toBeNull();
    await expectNoAxeViolations();
  });

  it("shows the approved privacy wording word for word", async () => {
    await renderApp();
    expect(screen.getByText(APPROVED_PRIVACY_WORDING).getAttribute("lang")).toBe("en");
  });

  it("shows the last sync time in the user's zone and says when it is offline", async () => {
    const world = sampleWorld();
    world.sync.online = false;
    await renderApp({ world });
    expect(await screen.findByText("Last synced 08:52, London time")).toBeTruthy();
    expect(screen.getByText(/^Offline\. Everything on this PC still works/)).toBeTruthy();
    expect(screen.queryByText("Stale")).toBeNull();
  });

  it("dates a last sync from another day, so a stale verdict does not look fresh", async () => {
    await renderApp({ now: Date.parse("2027-02-27T07:00:00Z") });
    expect(await screen.findByText("Last synced 26 Feb, 08:52, London time")).toBeTruthy();
    expect(screen.queryByText("Stale")).toBeNull();
  });

  /** The live line of the header that holds this word. */
  async function syncStatus(word: string) {
    const line = (await screen.findByText(word)).closest<HTMLElement>('[role="status"]');
    if (!line) throw new Error(`${word} is not in a live region`);
    return line;
  }

  it("says stale in words, with the age, once the last sync is more than a day old", async () => {
    const now = Date.parse("2027-03-09T10:00:00Z");
    const { unmount } = await renderApp({ now });
    const status = await syncStatus("Stale");
    expect(within(status).getByText("Stale")).toBeTruthy();
    expect(status.textContent).toContain("Last synced 26 Feb, 08:52, London time (11 days ago)");
    unmount();
    await renderApp({ now, language: "fr" });
    const statut = await syncStatus("Pas à jour");
    expect(within(statut).getByText("Pas à jour")).toBeTruthy();
    expect(statut.textContent).toContain("26 févr., 08:52 (Londres, il y a 11 jours)");
  });

  it("says stale when this PC has never synced", async () => {
    const world = sampleWorld();
    world.sync.last_synced_at = null;
    await renderApp({ world });
    const status = await syncStatus("Stale");
    expect(within(status).getByText("Stale")).toBeTruthy();
    expect(status.textContent).toContain("Not synced yet");
  });

  it("switches to French and to the dark theme by keyboard-reachable controls", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.selectOptions(screen.getByLabelText("Language"), "fr");
    expect(await screen.findByRole("heading", { name: "Préparation par section" })).toBeTruthy();
    expect(document.documentElement.lang).toBe("fr");
    const theme = screen.getByRole("button", { name: "Thème sombre" });
    await user.click(theme);
    expect(theme.getAttribute("aria-pressed")).toBe("true");
    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("keeps the language the person chose for the next start, and otherwise follows the system", async () => {
    localStorage.clear();
    const system = vi.spyOn(navigator, "language", "get").mockReturnValue("fr-CA");
    expect(startLanguage()).toBe("fr");
    const user = userEvent.setup();
    await renderApp({ path: at("desk"), language: "fr" });
    await user.selectOptions(screen.getByLabelText("Langue"), "en");
    expect(startLanguage()).toBe("en");
    localStorage.setItem("kotev.language", "tlh");
    expect(startLanguage()).toBe("fr");
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("storage is off", "SecurityError");
    });
    expect(startLanguage()).toBe("fr");
    vi.restoreAllMocks();
    localStorage.clear();
    system.mockRestore();
  });

  it("names the window after the screen, and moves the focus to the heading of the next one only", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await waitFor(() => expect(document.title).toBe("Authority Desk - KotevIQ"));
    expect(document.activeElement).toBe(document.body);
    await user.click(screen.getByRole("link", { name: "Alerts and reminders" }));
    const heading = await screen.findByRole("heading", { level: 1, name: "Alerts and reminders" }, COLD);
    await waitFor(() => expect(document.activeElement).toBe(heading));
    expect(document.title).toBe("Alerts and reminders - KotevIQ");
  });

  it("keeps the open tender in every link when it is not the newest one", async () => {
    const world = sampleWorld();
    const newest = "0b".repeat(32);
    world.session.current_tender_id = newest;
    await renderApp({ world, path: at("desk") });
    const nav = await screen.findByRole("navigation", { name: "Screens" });
    const targets = within(nav)
      .getAllByRole("link")
      .map((link) => link.getAttribute("href"));
    expect(targets).toContain(at("final-polish"));
    expect(targets.filter((href) => href?.includes(newest))).toEqual([]);
  });

  it.each([
    ["authority", [...SCREENS_BY_ROLE.authority].map(at)],
    ["bid_manager", [...SCREENS_BY_ROLE.bid_manager].map(at)],
  ] as const)("keeps_the_organisation_in_the_menu_of_the_%s_on_every_screen", async (role, paths) => {
    const user = userEvent.setup();
    const { history } = await renderApp({ world: buildScenarioWorld("ready_go", role).world, path: at("desk") });
    const link = async () =>
      within(await screen.findByRole("navigation", { name: "Screens" }, COLD)).getByRole("link", {
        name: "Organisation",
      });
    for (const path of paths) {
      history.push(path);
      await waitFor(() => expect(history.location.pathname).toBe(path));
      expect((await link()).getAttribute("href")).toBe("/organisation");
    }
    await user.click(await link());
    expect(await screen.findByRole("heading", { level: 1, name: "Organisation" }, COLD)).toBeTruthy();
    expect((await link()).getAttribute("aria-current")).toBe("page");
  });

  it("opens another tender from the same screen, and moves the focus to its heading", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const other = "0b".repeat(32);
    const title = "Refinery turnaround, Phase 2";
    world.extraWorkpacks = [
      {
        tender_id: other,
        title,
        buyer: null,
        reference_no: null,
        jurisdiction: null,
        status: "open",
        critical: false,
        key_epoch: 1,
        published_sections: 0,
        total_sections: 5,
        published_versions: 0,
        my_departments: [],
        created_at: 1,
      },
    ];
    await renderApp({ world, path: at("desk") });
    await user.selectOptions(await screen.findByLabelText("Open tender"), other);
    world.desk.tender.tender_id = other;
    world.desk.tender.title = title;
    await user.click(screen.getByRole("button", { name: "Open" }));
    const heading = await screen.findByRole("heading", { level: 1, name: title }, COLD);
    await waitFor(() => expect(document.activeElement).toBe(heading));
    const nav = screen.getByRole("navigation", { name: "Screens" });
    expect(within(nav).getByRole("link", { name: "Final Polish" }).getAttribute("href")).toContain(other);
  });

  it("refuses a reply that breaks the contract instead of showing it", async () => {
    const world = sampleWorld();
    const qaqc = world.desk.readiness.sections[0];
    if (!qaqc) throw new Error("fixture changed");
    qaqc.band = "go";
    await renderApp({ world, path: at("desk") });
    expect(await screen.findByRole("heading", { name: "This screen could not load" })).toBeTruthy();
    expect(screen.queryByText("GO")).toBeNull();
  });

  it("uc_13_a_team_pc_confirms_a_new_authority_key_from_the_shell", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.click(screen.getByText("Replace the Authority key"));
    const directory = new File([new Uint8Array([123, 34, 118, 34, 58, 49, 125])], "directory.json");
    await user.upload(screen.getByLabelText("New signed directory file"), directory);
    await user.type(screen.getByLabelText("New Authority fingerprint code"), "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await user.click(screen.getByRole("button", { name: "Confirm the new Authority key" }));
    expect(await screen.findByText("This PC now trusts the new Authority key.")).toBeTruthy();
  });

  it("a_team_pc_shows_the_pinned_authority_code", async () => {
    await renderApp({ path: at("desk") });
    expect(await screen.findByText("Pinned Authority code 4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S")).toBeTruthy();
  });

  it("wipes_this_pcs_heritage_index_from_the_shell_for_the_authority", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.click(screen.getByText("Wipe this PC's index of past bids"));
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    expect(await screen.findByText("Nothing was wiped. Type WIPE in capitals to confirm.")).toBeTruthy();
    await user.type(screen.getByLabelText("Type WIPE to confirm"), "WIPE");
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    expect(await screen.findByText("The index of past bids on this PC is empty.")).toBeTruthy();
  });

  it("wipes_this_pcs_heritage_index_from_the_shell_for_the_bid_manager", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, role: "bid_manager", person: "Ibrahim Sule" };
    await renderApp({ world, path: at("desk") });
    await user.click(screen.getByText("Wipe this PC's index of past bids"));
    await user.type(screen.getByLabelText("Type WIPE to confirm"), "WIPE");
    await user.click(screen.getByRole("button", { name: "Wipe this PC's index of past bids" }));
    expect(await screen.findByText("The index of past bids on this PC is empty.")).toBeTruthy();
  });

  it("destroys_local_data_only_after_the_typed_confirm", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.click(screen.getByText("Destroy local data on this PC"));
    await user.click(screen.getByRole("button", { name: "Destroy local data" }));
    expect(await screen.findByText("Local data was not destroyed.")).toBeTruthy();
    await user.type(screen.getByLabelText("Type DESTROY to confirm"), "DESTROY");
    await user.click(screen.getByRole("button", { name: "Destroy local data" }));
    expect(await screen.findByText("Local data on this PC was destroyed. Close KotevIQ.")).toBeTruthy();
  });

  it("uc_13_the_changes_that_would_be_lost_are_shown_before_the_local_data_is_destroyed", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.sync.unsent = 3;
    const { core, missingKeys } = await renderApp({ world, path: at("desk") });
    expect(await screen.findByText("Changes that wait on this PC: 3")).toBeTruthy();
    await user.click(screen.getByText("Destroy local data on this PC"));
    expect(screen.getByText(/^Changes that only this PC has: 3\./)).toBeTruthy();
    await expectNoAxeViolations();

    world.sync.unsent = 4;
    await user.type(screen.getByLabelText("Type DESTROY to confirm"), "DESTROY");
    await user.click(screen.getByRole("button", { name: "Destroy local data" }));
    expect(await screen.findByText(/More changes wait on this PC than this screen showed/)).toBeTruthy();
    expect(await screen.findByText(/^Changes that only this PC has: 4\./)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Destroy local data" }));
    expect(await screen.findByText("Local data on this PC was destroyed. Close KotevIQ.")).toBeTruthy();
    const told = core.calls.filter((call) => call.command === "destroy_local_data").map((call) => call.args?.told);
    expect(told).toEqual([3, 4]);
    expect(missingKeys).toEqual([]);
  });

  it.each([
    ["failed", () => Promise.reject({ code: "corrupt", message: "" })],
    ["did_not_answer_yet", () => new Promise<never>(() => {})],
  ])("uc_13_a_person_who_destroys_the_local_data_is_told_when_the_count_%s", async (_, count) => {
    const user = userEvent.setup();
    const { core, missingKeys } = await renderApp({
      path: at("desk"),
      around: (transport) => async (command, args) => {
        if (command === "sync_status") return count();
        return transport(command, args);
      },
    });
    await user.click(screen.getByText("Destroy local data on this PC"));
    expect(await screen.findByText(/^KotevIQ cannot read how many changes only this PC has/)).toBeTruthy();
    await user.type(screen.getByLabelText("Type DESTROY to confirm"), "DESTROY");
    await user.click(screen.getByRole("button", { name: "Destroy local data" }));
    expect(await screen.findByText("Local data on this PC was destroyed. Close KotevIQ.")).toBeTruthy();
    expect(core.calls.find((call) => call.command === "destroy_local_data")?.args?.told).toBeNull();
    expect(missingKeys).toEqual([]);
  });

  it("n_17_an_upload_that_stopped_is_not_shown_as_a_finished_sync", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.sync.last_pass = { ...QUIET_PASS, sync_end: "stopped", failure: { code: "not_found", message: "" } };
    await renderApp({ world, path: at("desk") });
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    expect(await screen.findByText(/^The sync did not finish\. Try again/)).toBeTruthy();
    expect(screen.queryByText(/^Synced:/)).toBeNull();
  });

  it("n_19_a_pc_that_the_hosted_place_refuses_for_its_clock_is_told_to_set_it_right", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const failure = { code: "clock_off" as const, message: "" };
    world.sync.last_pass = { ...QUIET_PASS, sync_end: "stopped", n_19: true, failure };
    world.clockOffsetMinutes = null;
    const { missingKeys } = await renderApp({ world, path: at("alerts") });
    const alert = await screen.findByRole("alert", { name: "Sync and clock warnings" });
    expect(alert.textContent).toMatch(/^The place where Work Packs are kept refuses this PC, .* 5 minutes apart\./);
    expect(alert.textContent).not.toMatch(/clock_off|10 minutes/);
    expect(await screen.findByText(/^More than 5 minutes from the clock of the Work Pack server/)).toBeTruthy();
    expect(screen.queryByText("Everything passed its checks")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    expect(await screen.findByText(/^The sync did not finish\. Set the clock of this PC right/)).toBeTruthy();
    expect(missingKeys).toEqual([]);
    await expectNoAxeViolations();
  });

  const denied = { code: "denied" as const, message: "" };
  const FOUND = [
    // What the pass found, the Alerts screen, and the header.
    ["no_pass_yet", null, "None since KotevIQ started", null],
    [
      "a_failed_pull",
      { sync_end: "stopped", failure: denied },
      "It did not finish (denied)",
      /did not finish \(denied\)/,
    ],
    ["an_outage", { sync_end: "out_of_reach" }, /^KotevIQ could not reach everything/, null],
    [
      "an_outage_of_an_hour",
      { sync_end: "out_of_reach", n_17: true },
      /^KotevIQ could not reach everything/,
      /^For more than an hour, KotevIQ has not reached/,
    ],
    [
      "an_outage_and_a_refused_object",
      { sync_end: "out_of_reach", n_17: true, left_out: true, n_17_objects: ["directory/4.json"] },
      /directory\/4\.json/,
      /^The last sync left out directory\/4\.json/,
    ],
    [
      "an_hour_in_which_nothing_could_be_sent",
      { sync_end: "stopped", n_17: true, failure: denied },
      "It did not finish (denied)",
      /^The last sync did not finish \(denied\)\.$/,
    ],
    [
      "an_outage_and_a_failed_check_of_the_reminders",
      { sync_end: "out_of_reach", reminders_failure: denied },
      /^KotevIQ could not reach everything/,
      /^KotevIQ could not finish its last check of the reminders/,
    ],
  ] as const;

  it.each(FOUND)("n_17_after_%s_the_window_says_so_and_nothing_else", async (_name, found, tile, header) => {
    const world = sampleWorld();
    world.sync.last_pass = found && {
      ...QUIET_PASS,
      ...found,
      n_17_objects: [...("n_17_objects" in found ? found.n_17_objects : [])],
    };
    await renderApp({ world, path: at("alerts") });
    const integrity = within(await screen.findByRole("region", { name: "Sync and clock" }));
    const told = await integrity.findByText(tile);
    expect(told.closest("div")?.className.includes("bg-nogo-wash")).toBe(found !== null && "n_17" in found);
    expect(screen.queryByText("Everything passed its checks")).toBeNull();
    const alert = screen.queryByRole("alert", { name: "Sync and clock warnings" });
    if (header === null) expect(alert).toBeNull();
    else expect(alert?.textContent).toMatch(header);
  });

  it("n_19_a_clock_that_no_other_pc_can_be_compared_with_is_not_called_right", async () => {
    const world = sampleWorld();
    world.clockOffsetMinutes = null;
    await renderApp({ world, path: at("alerts") });
    expect(await screen.findByText("No other PC to compare it with yet")).toBeTruthy();
  });

  it("refuses a re-pin when the directory file is missing", async () => {
    const user = userEvent.setup();
    await renderApp({ path: at("desk") });
    await user.click(screen.getByText("Replace the Authority key"));
    await user.click(screen.getByRole("button", { name: "Confirm the new Authority key" }));
    expect(await screen.findByText("The new Authority key was refused.")).toBeTruthy();
  });

  it("reports offline status on manual Sync Work Pack and lets an enrolled PC join from NoTender", async () => {
    const user = userEvent.setup();
    const offlineWorld = sampleWorld();
    offlineWorld.sync.online = false;
    const { unmount } = await renderApp({ world: offlineWorld, path: at("desk") });
    await user.click(screen.getByRole("button", { name: "Sync Work Pack" }));
    expect(await screen.findByText(/The place where Work Packs are kept cannot be reached/)).toBeTruthy();
    unmount();

    const emptyWorld = sampleWorld();
    emptyWorld.session.current_tender_id = null;
    await renderApp({ world: emptyWorld, path: "/" });
    expect(await screen.findByRole("heading", { name: "No open tender" })).toBeTruthy();
    const input = screen.getByLabelText("Tender ID");
    await user.type(input, "bad-id");
    await user.click(screen.getByRole("button", { name: "Join this tender" }));
    expect(await screen.findByText(/This is not a tender ID/)).toBeTruthy();

    await user.clear(input);
    await user.type(input, ids.tender);
    await user.click(screen.getByRole("button", { name: "Join this tender" }));
    expect(await screen.findByRole("heading", { name: /Coastal gas pipeline/ })).toBeTruthy();
  });
});
