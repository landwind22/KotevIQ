import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ids, leadWorld, type MemoryWorld, sampleLicence, sampleWorld } from "../../bindings/memory";
import { type ErrorCode, Licence } from "../../bindings/schema";
import type { Language } from "../../shared/i18n/format";
import { answer, COLD, expectNoAxeViolations, renderApp } from "../../test/render";

const ORG = "/organisation";
const CODE = "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S";

const people = () => screen.findByRole("region", { name: "People and their PCs" });

async function person(name: string) {
  const panel = await people();
  const row = within(panel).getByRole("heading", { level: 3, name }).closest("li");
  if (!row) throw new Error(`${name} is not listed`);
  return within(row);
}

/** An organisation on its first day: only the Authority is listed, and no tender exists. */
function firstDay(): MemoryWorld {
  const world = sampleWorld();
  world.session.current_tender_id = null;
  world.place = { kind: "private_folder", folder_name: null, reachable: true };
  world.directory = {
    serial: 1,
    authority_code: CODE,
    devices: [
      {
        device_id: ids.key.finance,
        key_id: ids.key.authority,
        person: "Ngozi Eze",
        role: "authority",
        status: "active",
        fingerprint_code: CODE,
      },
    ],
  };
  return world;
}

afterEach(() => vi.restoreAllMocks());

describe("the organisation", () => {
  it("uc_13_the_first_day_leads_from_an_empty_home_to_the_screen_that_takes_the_documents", async () => {
    const user = userEvent.setup();
    const { core, history } = await renderApp({ world: firstDay() });
    await screen.findByRole("heading", { level: 1, name: "No open tender" });
    const place = await screen.findByRole("region", { name: "Where Work Packs are kept" });
    expect(within(place).getByText("Only on this PC")).toBeTruthy();
    await user.click(within(place).getByRole("button", { name: "Choose the shared folder" }));
    expect(await within(place).findByText("Work Packs are now kept in Bids share.")).toBeTruthy();
    expect(within(place).getByText("Shared folder")).toBeTruthy();

    await user.click(screen.getByRole("link", { name: "Add or manage people" }));
    await screen.findByRole("heading", { level: 1, name: "Organisation" }, COLD);
    const panel = await people();
    await user.type(within(panel).getByLabelText("Name"), "Amina Yusuf");
    await user.type(within(panel).getByLabelText("Keys from their PC"), '{{"device_id":"new"}');
    await user.type(within(panel).getByLabelText("Code they read aloud"), CODE);
    await user.click(within(panel).getByRole("button", { name: "Add this PC" }));
    expect(await within(panel).findByText(/The PC of Amina Yusuf was added/)).toBeTruthy();
    expect(core.calls.find((call) => call.command === "add_directory_device")?.args).toMatchObject({
      keyId: null,
      person: "Amina Yusuf",
      role: "department_lead",
    });
    expect((await person("Amina Yusuf")).getByText("Department Lead, active")).toBeTruthy();

    await user.type(screen.getByLabelText("Tender title"), "Coastal gas pipeline");
    await user.click(screen.getByRole("button", { name: "Start this tender" }));
    await waitFor(() => expect(history.location.pathname).toMatch(/^\/tenders\/[0-9a-f]{64}\/operations$/));
  });

  it("uc_13_cancelling_the_folder_picker_changes_nothing_and_a_refused_folder_says_why", async () => {
    const user = userEvent.setup();
    const world = firstDay();
    world.pickedFolder = null;
    await renderApp({ world });
    const place = await screen.findByRole("region", { name: "Where Work Packs are kept" });
    await user.click(within(place).getByRole("button", { name: "Choose the shared folder" }));
    await waitFor(() =>
      expect(within(place).getByRole("button", { name: "Choose the shared folder" })).toHaveProperty("disabled", false),
    );
    expect(within(place).getByText("Only on this PC")).toBeTruthy();
    expect(within(place).queryByRole("alert")?.textContent ?? "").toBe("");
  });

  it("fr_01_lists_the_tenders_and_joins_one_by_its_id", async () => {
    const user = userEvent.setup();
    const { core, history } = await renderApp({ path: ORG });
    const tenders = await screen.findByRole("region", { name: "Tenders on this PC" });
    expect(await within(tenders).findByRole("rowheader", { name: /Coastal gas pipeline/ })).toBeTruthy();
    await user.type(screen.getByLabelText("Tender ID"), "not an id");
    await user.click(screen.getByRole("button", { name: "Join this tender" }));
    expect(await screen.findByText(/This is not a tender ID/)).toBeTruthy();
    expect(core.calls.some((call) => call.command === "join_workpack")).toBe(false);
    await user.clear(screen.getByLabelText("Tender ID"));
    await user.type(screen.getByLabelText("Tender ID"), ` ${ids.tender.toUpperCase()} `);
    await user.click(screen.getByRole("button", { name: "Join this tender" }));
    await waitFor(() => expect(history.location.pathname).toBe(`/tenders/${ids.tender}/desk`));
  });

  it("n_19_a_tender_that_was_not_joined_for_the_clock_of_this_pc_names_the_clock", async () => {
    const user = userEvent.setup();
    await renderApp({
      path: ORG,
      around: (transport) => async (command, args) => {
        if (command === "join_workpack") throw { code: "clock_off", message: "" };
        return transport(command, args);
      },
    });
    await user.type(await screen.findByLabelText("Tender ID"), ids.tender);
    await user.click(screen.getByRole("button", { name: "Join this tender" }));
    expect(await screen.findByText(/^The tender was not joined, because the clock of this PC/)).toBeTruthy();
  });

  it("says so, with the whole ID to copy by hand, when the clipboard refuses", async () => {
    const user = userEvent.setup();
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new DOMException("no", "NotAllowedError"));
    await renderApp({ path: ORG });
    const tenders = await screen.findByRole("region", { name: "Tenders on this PC" });
    await user.click(await within(tenders).findByRole("button", { name: "Copy the tender ID" }));
    expect((await within(tenders).findByRole("alert")).textContent).toContain(ids.tender);
  });

  it("uc_16_renames_hands_over_and_revokes_each_person_from_their_own_row", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: ORG });
    let row = await person("Tunde Bakare");
    await user.click(row.getByText("Change this person"));
    await user.type(row.getByLabelText("New name for Tunde Bakare"), "Amina HSE");
    await user.click(row.getByRole("button", { name: "Rename" }));
    expect(await screen.findByText("Tunde Bakare is now named Amina HSE.")).toBeTruthy();
    row = await person("Amina HSE");
    await user.type(row.getByLabelText("Who takes over from Amina HSE"), "Successor");
    await user.click(row.getByRole("button", { name: "Hand over the key" }));
    await answer(user, "Hand over the key");
    expect(await screen.findByText(/The key of Amina HSE now belongs to Successor/)).toBeTruthy();
    row = await person("Successor");
    await user.click(row.getByRole("button", { name: "Revoke the key" }));
    const question = await screen.findByRole("alertdialog", { name: "Revoke the key of Successor?" });
    await expectNoAxeViolations();
    expect(question.textContent).toContain("can never be used again");
    await answer(user, "Revoke the key");
    expect(await screen.findByText("The key of Successor was revoked.")).toBeTruthy();
    expect((await person("Successor")).queryByText("Change this person")).toBeNull();
    expect(core.calls).toContainEqual({ command: "revoke_key", args: { keyId: ids.key.hse } });
  });

  it("uc_13_stops_using_a_pc_signs_the_directory_and_replaces_the_pc_of_someone_listed", async () => {
    const user = userEvent.setup();
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-directory");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    const { core } = await renderApp({ path: ORG });
    const row = await person("Tunde Bakare");
    await user.click(row.getByText("Change this person"));
    await user.click(row.getByRole("button", { name: "Stop using this PC" }));
    await answer(user, "Stop using this PC");
    expect(await screen.findByText("The PC of Tunde Bakare is inactive.")).toBeTruthy();
    const panel = await people();
    await user.click(within(panel).getByRole("button", { name: "Sign and download the directory" }));
    expect(await within(panel).findByText("The signed directory was downloaded.")).toBeTruthy();

    await user.selectOptions(
      within(panel).getByLabelText("Whose PC is it?"),
      "Tunde Bakare, in place of their present PC",
    );
    expect(within(panel).queryByLabelText("Name")).toBeNull();
    await user.type(within(panel).getByLabelText("Keys from their PC"), '{{"device_id":"spare"}');
    await user.type(within(panel).getByLabelText("Code they read aloud"), CODE);
    await user.click(within(panel).getByRole("button", { name: "Add this PC" }));
    expect(await within(panel).findByText(/The PC of Tunde Bakare was added/)).toBeTruthy();
    expect(core.calls.find((call) => call.command === "add_directory_device")?.args).toMatchObject({
      keyId: ids.key.hse,
      person: null,
      role: "department_lead",
    });
  });

  it("uc_16_a_holder_nobody_has_named_is_shown_by_role_until_the_authority_names_them", async () => {
    const user = userEvent.setup();
    const world = firstDay();
    world.directory?.devices.push({
      device_id: ids.key.hse,
      key_id: ids.key.hse,
      person: null,
      role: "department_lead",
      status: "active",
      fingerprint_code: CODE,
    });
    await renderApp({ world, path: ORG });
    const unnamed = `Unnamed Department Lead (…${ids.key.hse.slice(-6)})`;
    const row = await person(unnamed);
    await user.click(row.getByText("Change this person"));
    await user.type(row.getByLabelText(`New name for ${unnamed}`), "Tunde Bakare");
    await user.click(row.getByRole("button", { name: "Rename" }));
    expect((await person("Tunde Bakare")).getByText("Department Lead, active")).toBeTruthy();
  });

  it("uc_13_each_mistake_in_a_new_pc_is_named_beside_its_field", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: ORG });
    const panel = within(await people());
    const add = () => user.click(panel.getByRole("button", { name: "Add this PC" }));
    await add();
    expect(await panel.findByText("Type the person's name.")).toBeTruthy();
    expect(panel.getByLabelText("Name").getAttribute("aria-invalid")).toBe("true");
    await user.type(panel.getByLabelText("Name"), "Tunde Bakare");
    await add();
    expect(await panel.findByText("Paste the keys from their PC.")).toBeTruthy();
    await user.type(panel.getByLabelText("Keys from their PC"), '{{"device_id":"new"}');
    await user.type(panel.getByLabelText("Code they read aloud"), "4F7KQ");
    await add();
    expect(await panel.findByText(/The code has a typing error/)).toBeTruthy();
    expect(core.calls.some((call) => call.command === "add_directory_device")).toBe(false);
    await user.clear(panel.getByLabelText("Code they read aloud"));
    await user.type(panel.getByLabelText("Code they read aloud"), CODE);
    await add();
    expect(await panel.findByText(/Someone on the list already has this name/)).toBeTruthy();
  });

  it("c_11_a_department_lead_has_no_organisation_screen", async () => {
    const { history } = await renderApp({ world: leadWorld(), path: ORG });
    await waitFor(() => expect(history.location.pathname).toMatch(/my-section$/));
    expect(screen.queryByRole("link", { name: "Organisation" })).toBeNull();
  });

  it.each<Language>(["en", "fr"])("passes axe in %s with and without a tender", async (language) => {
    const { missingKeys, unmount } = await renderApp({ path: ORG, language });
    await screen.findByRole("region", {
      name: language === "en" ? "People and their PCs" : "Les personnes et leurs PC",
    });
    await expectNoAxeViolations();
    unmount();
    const home = await renderApp({ world: firstDay(), language });
    await screen.findByRole("region", {
      name: language === "en" ? "Where Work Packs are kept" : "Emplacement des Work Packs",
    });
    await expectNoAxeViolations();
    expect([...missingKeys, ...home.missingKeys]).toEqual([]);
  });

  it("fr_03_a_new_tender_is_started_with_the_owners_chosen_for_its_sections", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: ORG });
    const form = await screen.findByRole("region", { name: "Start a new tender" });
    const hse = await within(form).findByRole("combobox", { name: "HSE" });
    expect(within(hse).getByRole<HTMLOptionElement>("option", { selected: true }).text).toBe("Tunde Bakare");
    await user.type(within(form).getByLabelText("Tender title"), "Jetty repair");
    await user.selectOptions(hse, "Funmi Adeyemi");
    await user.click(within(form).getByRole("button", { name: "Start this tender" }));
    await waitFor(() => expect(core.calls.some((call) => call.command === "create_workpack")).toBe(true));
    const sent = core.calls.find((call) => call.command === "create_workpack")?.args;
    expect(sent?.owners).toContainEqual({ department: "hse", keyId: ids.key.finance });
    expect(sent?.owners).toContainEqual({ department: "qa_qc", keyId: ids.key.qaqc });
  });

  it("fr_106_the_authority_enters_the_names_that_tell_the_own_files_from_others", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.organisationNames = [];
    await renderApp({ path: ORG, world });
    const panel = within(await screen.findByRole("region", { name: "Names of your organisation" }));
    expect(panel.getByText("Not entered")).toBeTruthy();
    const field = panel.getByRole("textbox", { name: "Names, one on each line" });
    await user.type(field, "Kestrel Marine Ltd{Enter}KML{Enter}");
    await user.click(panel.getByRole("button", { name: "Save the names" }));
    expect(await panel.findByText(/The names are saved/)).toBeTruthy();
    expect(field).toHaveProperty("value", "Kestrel Marine Ltd\nKML");
    expect(panel.queryByText("Not entered")).toBeNull();

    await user.type(field, "{Enter}S.A.R.L.");
    expect(panel.queryByText(/The names are saved/)).toBeNull();
    await user.click(panel.getByRole("button", { name: "Save the names" }));
    const alert = await panel.findByText(/an ending such as “Ltd” alone is not a name/);
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(field.getAttribute("aria-describedby")).toContain(alert.closest('[role="alert"]')?.id);
    expect(field).toHaveProperty("value", "Kestrel Marine Ltd\nKML\nS.A.R.L.");
    expect(world.organisationNames).toEqual(["Kestrel Marine Ltd", "KML"]);
    await expectNoAxeViolations();

    await user.clear(field);
    await user.click(panel.getByRole("button", { name: "Save the names" }));
    expect(await panel.findByText(/The names are removed/)).toBeTruthy();
    expect(panel.getByText("Not entered")).toBeTruthy();
  });

  it("fr_106_what_is_typed_while_the_names_are_saved_stays_and_a_pasted_table_row_is_several_names", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.organisationNames = [];
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await renderApp({
      path: ORG,
      world,
      around: (transport) => async (command, args) => {
        if (command === "set_organisation_names") await held;
        return transport(command, args);
      },
    });
    const panel = within(await screen.findByRole("region", { name: "Names of your organisation" }));
    const field = panel.getByRole("textbox", { name: "Names, one on each line" });
    await user.click(field);
    await user.paste("Kestrel Marine Ltd\tKML");
    await user.click(panel.getByRole("button", { name: "Save the names" }));
    await user.type(field, "{Enter}Kestrel Offshore");
    const button = panel.getByRole("button", { name: "Save the names" });
    expect(button, "a second save could overtake the first one").toHaveProperty("disabled", true);
    release();
    await waitFor(() => expect(world.organisationNames).toEqual(["Kestrel Marine Ltd", "KML"]));
    await waitFor(() => expect(panel.queryByText("Not entered")).toBeNull());
    expect(field).toHaveProperty("value", "Kestrel Marine Ltd\tKML\nKestrel Offshore");
    expect(panel.queryByText(/The names are saved/), "one of them is not").toBeNull();
    await user.click(button);
    expect(await panel.findByText(/The names are saved/)).toBeTruthy();
    expect(world.organisationNames).toEqual(["Kestrel Marine Ltd", "KML", "Kestrel Offshore"]);
  });

  it("fr_106_a_save_that_still_runs_holds_back_another_one_after_a_visit_to_another_screen", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await renderApp({
      path: ORG,
      world,
      around: (transport) => async (command, args) => {
        if (command === "set_organisation_names") await held;
        return transport(command, args);
      },
    });
    const form = async () => within(await screen.findByRole("region", { name: "Names of your organisation" }));
    await user.type((await form()).getByRole("textbox"), "{Enter}KML");
    await user.click((await form()).getByRole("button", { name: "Save the names" }));
    await user.click(screen.getByRole("link", { name: "Operations" }));
    await screen.findByRole("heading", { level: 1, name: "Operations" }, COLD);
    await user.click(screen.getByRole("link", { name: "Organisation" }));
    const button = (await form()).getByRole("button", { name: "Save the names" });
    expect(button).toHaveProperty("disabled", true);
    release();
    await waitFor(() => expect(button).toHaveProperty("disabled", false));
    expect((await form()).getByRole("textbox")).toHaveProperty("value", "Kestrel Marine Ltd\nKML");
  });

  it("fr_106_a_read_that_began_before_the_save_does_not_put_the_old_names_back", async () => {
    const user = userEvent.setup();
    const releases: Record<string, () => void> = {};
    const until = (what: string) =>
      new Promise<void>((resolve) => {
        releases[what] = resolve;
      });
    let reads = 0;
    let now = 0;
    const clock = vi.spyOn(Date, "now").mockImplementation(() => now);
    const { core } = await renderApp({
      path: ORG,
      around: (transport) => async (command, args) => {
        const answer = await transport(command, args);
        if (command === "organisation_names") {
          reads += 1;
          if (reads === 2) await until("read");
        }
        return answer;
      },
    });
    const form = async () => within(await screen.findByRole("region", { name: "Names of your organisation" }));
    const field = async () => (await form()).getByRole("textbox");
    await field();
    await user.click(screen.getByRole("link", { name: "Operations" }));
    await screen.findByRole("heading", { level: 1, name: "Operations" }, COLD);
    now += 11_000;
    await user.click(screen.getByRole("link", { name: "Organisation" }));
    await waitFor(() => expect(reads).toBe(2));
    await user.type(await field(), "{Enter}KML");
    await user.click((await form()).getByRole("button", { name: "Save the names" }));
    await (await form()).findByText(/The names are saved/);
    releases.read?.();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(await field()).toHaveProperty("value", "Kestrel Marine Ltd\nKML");
    expect(core.calls.filter((call) => call.command === "set_organisation_names")).toHaveLength(1);
    clock.mockRestore();
  });

  it("fr_106_names_that_cannot_be_read_say_so_and_can_be_read_again", async () => {
    const user = userEvent.setup();
    let isDown = true;
    await renderApp({
      path: ORG,
      around: (transport) => async (command, args) => {
        if (command === "organisation_names" && isDown) throw { code: "unavailable" };
        return transport(command, args);
      },
    });
    const panel = within(await screen.findByRole("region", { name: "Names of your organisation" }));
    expect(panel.getByRole("alert").textContent).toBe("The names could not be read.");
    expect(panel.queryByRole("textbox")).toBeNull();
    isDown = false;
    await user.click(panel.getByRole("button", { name: "Try again" }));
    expect(await panel.findByRole("textbox")).toHaveProperty("value", "Kestrel Marine Ltd");
  });

  it("fr_106_the_others_read_the_names_and_cannot_change_them", async () => {
    const world = sampleWorld();
    world.session = { ...world.session, role: "bid_manager", person: "Ibrahim Sule" };
    const { unmount } = await renderApp({ path: ORG, world });
    const shown = within(await screen.findByRole("region", { name: "Names of your organisation" }));
    expect(shown.getByText("Kestrel Marine Ltd")).toBeTruthy();
    expect(shown.queryByRole("textbox")).toBeNull();
    unmount();
    world.organisationNames = [];
    await renderApp({ path: ORG, world });
    expect(await screen.findByText(/This PC has no names yet/)).toBeTruthy();
  });
});

describe("the names of other clients", () => {
  const clients = async () => within(await screen.findByRole("region", { name: "Names of other clients" }));

  it("fr_34_the_authority_enters_them_and_the_own_names_stay_as_they_are", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const { core, missingKeys } = await renderApp({ path: ORG, world });
    const field = (await clients()).getByRole("textbox", { name: "Clients, one on each line" });
    await user.type(field, "Okpai Power{Enter}Harbour Authority");
    await user.click((await clients()).getByRole("button", { name: "Save the clients" }));
    expect(await (await clients()).findByText(/^The clients are saved/)).toBeTruthy();
    expect(core.calls.find((call) => call.command === "set_organisation_names")?.args).toEqual({
      names: ["Kestrel Marine Ltd"],
      clients: ["Okpai Power", "Harbour Authority"],
    });
    const own = within(screen.getByRole("region", { name: "Names of your organisation" }));
    await user.type(own.getByRole("textbox"), "{Enter}KML");
    await user.click(own.getByRole("button", { name: "Save the names" }));
    expect(await own.findByText(/^The names are saved/)).toBeTruthy();
    expect(world.clientNames).toEqual(["Okpai Power", "Harbour Authority"]);

    await user.type(field, "{Enter}Kestrel Marine");
    await user.click((await clients()).getByRole("button", { name: "Save the clients" }));
    expect(await (await clients()).findByText(/The names of your own organisation do not belong here/)).toBeTruthy();
    expect(world.clientNames).toEqual(["Okpai Power", "Harbour Authority"]);
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });

  it("fr_34_the_others_read_them_and_cannot_change_them", async () => {
    const world = sampleWorld();
    world.session = { ...world.session, role: "bid_manager", person: "Ibrahim Sule" };
    const { unmount } = await renderApp({ path: ORG, world });
    expect((await clients()).getByText("The Authority entered no other clients yet.")).toBeTruthy();
    unmount();
    world.clientNames = ["Okpai Power"];
    await renderApp({ path: ORG, world });
    expect((await clients()).getByText("Okpai Power")).toBeTruthy();
    expect((await clients()).queryByRole("textbox")).toBeNull();
  });
});

describe("the licence of this PC", () => {
  const licencePanel = (name = "Licence of this PC") => screen.findByRole("region", { name });

  it("fr_70_the_authority_sends_the_code_and_installs_the_licence_that_comes_back", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ORG });
    const panel = await licencePanel();
    expect(within(panel).getByText("No licence yet")).toBeTruthy();
    await user.click(within(panel).getByRole("button", { name: "Copy the code" }));
    expect(await within(panel).findByText("Code copied.")).toBeTruthy();
    expect(await navigator.clipboard.readText()).toBe(sampleLicence("not_installed").activation_code);

    await user.click(within(panel).getByRole("button", { name: "Choose a licence file" }));
    expect(await within(panel).findByText("Licence installed.")).toBeTruthy();
    expect(within(panel).getByText("Valid")).toBeTruthy();
    // It ends as 1 January begins in UTC, so the last day is the one before.
    expect(within(panel).getByText("This licence allows 5 people. Its last day is 31 December 2027.")).toBeTruthy();
  });

  it("fr_70_a_refused_licence_file_says_why_and_leaves_the_licence_as_it_was", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.licence = sampleLicence("expires_soon");
    await renderApp({ world, path: ORG });
    const panel = await licencePanel();
    const refusals: [ErrorCode, RegExp][] = [
      ["licence_unreadable", /This file is not a KotevIQ licence/],
      ["licence_not_genuine", /The vendor did not sign this licence/],
      ["licence_for_another_pc", /This licence was issued for another PC/],
      ["licence_expired", /This licence has already ended/],
      ["unavailable", /KotevIQ could not install the licence/],
    ];
    for (const [code, reason] of refusals) {
      world.pickedLicence = code;
      await user.click(within(panel).getByRole("button", { name: "Choose a licence file" }));
      expect(await within(panel).findByText(reason)).toBeTruthy();
      expect(within(panel).getByText("Ends soon")).toBeTruthy();
    }
    world.pickedLicence = null;
    await user.click(within(panel).getByRole("button", { name: "Choose a licence file" }));
    await waitFor(() => expect(within(panel).queryByText(/KotevIQ could not install the licence/)).toBeNull());
  });

  it.each(Licence.shape.state.options)("the_state_%s_of_the_licence_passes_axe_and_is_translated", async (state) => {
    for (const language of ["en", "fr"] as const) {
      const world = sampleWorld();
      world.licence = sampleLicence(state);
      const { missingKeys, unmount } = await renderApp({ world, path: ORG, language });
      const panel = await licencePanel(language === "en" ? undefined : "Licence de ce PC");
      expect(within(panel).queryAllByRole("button")).toHaveLength(state === "no_vendor_key" ? 0 : 2);
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
