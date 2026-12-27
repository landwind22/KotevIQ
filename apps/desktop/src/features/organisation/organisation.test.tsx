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

  it("every_state_of_the_licence_passes_axe_and_is_translated", async () => {
    for (const state of Licence.shape.state.options) {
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
    }
  });
});
