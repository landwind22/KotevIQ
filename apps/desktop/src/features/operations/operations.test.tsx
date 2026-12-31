import { QueryClient } from "@tanstack/react-query";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { CodeSymbols, PlainDate, ReqId, TenderId } from "../../bindings/schema";
import { answer, COLD, expectNoAxeViolations, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;

describe("Operations and governance screen", () => {
  it("fr_90_fr_30_fr_73_toggles_critical_flag_and_exports_ics_and_signed_audit_log", async () => {
    const user = userEvent.setup();
    const createUrl = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-test");
    const revokeUrl = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    await renderApp({ path: OPS });
    expect(await screen.findByRole("heading", { level: 1, name: "Operations" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Critical tender: on" }));
    expect(
      await screen.findByText("This tender is no longer critical. SMS reminders run in the last 72 hours only."),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Critical tender: off" }));
    expect(
      await screen.findByText("This tender is critical. SMS reminders run for the whole time before the deadline."),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Download calendar (.ics)" }));
    expect(await screen.findByText("The calendar file was downloaded.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Download the signed audit log" }));
    expect(await screen.findByText("The signed audit log was downloaded.")).toBeTruthy();
    expect(createUrl).toHaveBeenCalledTimes(2);
    expect(revokeUrl).toHaveBeenCalledTimes(2);

    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

  it("fr_97_fr_06_c_06_answers_qa_ingests_addendum_and_updates_deadline", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS, files: [new File(["10.1 Bidder shall provide a schedule."], "Addendum 1.md")] });
    await screen.findByRole("heading", { level: 1, name: "Operations" });

    const qaInput = screen.getByLabelText("Question");
    await user.type(qaInput, "ISO 45001");
    await user.click(screen.getByRole("button", { name: "Ask" }));
    expect(await screen.findByText(/Clause 6\.2\.1, page 21/)).toBeTruthy();
    await user.clear(qaInput);
    await user.type(qaInput, "quantum propulsion subsystem");
    await user.click(screen.getByRole("button", { name: "Ask" }));
    expect(
      await screen.findByText(
        "No requirement in this tender matches the question. Try the words that the tender uses.",
      ),
    ).toBeTruthy();

    expect(screen.queryByLabelText("Document or addendum text")).toBeNull();
    await user.click(screen.getByLabelText("These files are addenda"));
    await user.click(screen.getByRole("button", { name: "Choose files and read them" }));
    expect(await screen.findByText(/Addendum 1\.md was read as an addendum\. Requirements found: 1\./)).toBeTruthy();

    const tzInput = screen.getByLabelText("Time zone of the tender");
    await user.clear(tzInput);
    await user.type(tzInput, "Europe/London");
    await user.click(screen.getByRole("button", { name: "Update deadline" }));
    expect(await screen.findByText("The deadline was saved and logged.")).toBeTruthy();
  });

  it("c_06_shows_the_confirmed_deadline_and_reads_a_new_one_on_the_tenders_own_clock", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    const instant = await screen.findByLabelText<HTMLInputElement>("Date and time");
    // 15:00 UTC is 16:00 in Lagos, which is what the tender prints.
    expect(instant.value).toBe("2027-03-10T16:00");
    expect(screen.getByLabelText<HTMLInputElement>("Time zone of the tender").value).toBe("Africa/Lagos");
    expect(screen.getByLabelText<HTMLInputElement>("Submission method").readOnly).toBe(true);

    fireEvent.change(instant, { target: { value: "2027-03-12T09:30" } });
    const form = instant.closest("form");
    if (!form) throw new Error("the deadline is not in a form");
    expect(within(form).getByText(/12 Mar 2027, 09:30 GMT\+1 in Lagos/)).toBeTruthy();
    expect(within(form).getByText(/08:30.*London/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Update deadline" }));
    await screen.findByText("The deadline was saved and logged.");
    const sent = core.calls.find((call) => call.command === "confirm_or_change_deadline");
    expect(sent?.args).toMatchObject({ deadlineMs: Date.parse("2027-03-12T08:30:00Z"), tz: "Africa/Lagos" });
    await waitFor(() => expect(instant.value).toBe("2027-03-12T09:30"));
  });

  it("c_06_survives_a_deadline_typed_one_digit_at_a_time", async () => {
    await renderApp({ path: OPS });
    const instant = await screen.findByLabelText<HTMLInputElement>("Date and time");
    // What a browser reports while someone types the year 2028.
    for (const year of ["0002", "0020", "0202", "2028"]) {
      fireEvent.change(instant, { target: { value: `${year}-03-10T16:00` } });
      expect(screen.getByRole("heading", { level: 1, name: "Operations" })).toBeTruthy();
      expect(screen.getByRole("button", { name: "Update deadline" })).toHaveProperty("disabled", year !== "2028");
    }
  });

  it("c_06_keeps_a_correction_typed_while_the_save_finishes_and_one_outcome_on_show", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ world, path: OPS });
    const instant = await screen.findByLabelText<HTMLInputElement>("Date and time");
    const save = screen.getByRole("button", { name: "Update deadline" });
    expect(save).toHaveProperty("disabled", true);
    fireEvent.change(instant, { target: { value: "2027-03-12T09:30" } });
    fireEvent.click(save);
    fireEvent.change(instant, { target: { value: "2027-03-12T10:30" } });
    await screen.findByText("The deadline was saved and logged.");
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    expect(instant.value).toBe("2027-03-12T10:30");
    expect(world.desk.tender.confirmed?.deadline.at).toBe(Date.parse("2027-03-12T08:30:00Z"));

    // The same change arrives from another PC first, so the core refuses this one.
    const confirmed = world.desk.tender.confirmed;
    if (!confirmed) throw new Error("fixture changed");
    confirmed.deadline.at = Date.parse("2027-03-12T09:30:00Z");
    await user.click(save);
    expect(await screen.findByText("The deadline was not saved. Try again.")).toBeTruthy();
    expect(screen.queryByText("The deadline was saved and logged.")).toBeNull();
  });

  it("starts every form afresh when another tender opens on the same screen", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const { history } = await renderApp({ world, path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations" });
    await user.type(screen.getByLabelText("Question"), "ISO 45001");
    const other = "0b".repeat(32);
    world.desk.tender.tender_id = other;
    world.operations.tender_id = other;
    act(() => history.push(`/tenders/${other}/operations`));
    await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>("Question").value).toBe(""), COLD);
    expect(document.activeElement?.textContent).toBe("Operations");
  });

  it("fr_74_leaves_nothing_read_or_sent_before_the_lock_in_memory", async () => {
    const user = userEvent.setup();
    const mounted = vi.spyOn(QueryClient.prototype, "mount");
    await renderApp({ path: OPS });
    const client = mounted.mock.contexts[0] as QueryClient;
    mounted.mockRestore();
    await screen.findByRole("heading", { level: 1, name: "Operations" });
    await user.type(screen.getByLabelText("Set passcode (15+ characters)"), "pilot-pass-2026");
    await user.click(screen.getByRole("button", { name: "Save passcode" }));
    await screen.findByText(/The passcode is set/);
    expect(
      JSON.stringify(
        client
          .getMutationCache()
          .getAll()
          .map((m) => m.state.variables),
      ),
    ).toContain("pilot-pass");
    await user.click(screen.getByRole("button", { name: "Lock now" }));
    await screen.findByRole("heading", { level: 1, name: "KotevIQ is locked" });
    await waitFor(() => expect(client.getQueryCache().getAll()).toEqual([]));
    expect(client.getMutationCache().getAll()).toEqual([]);
  });

  it("c_06_starts_empty_until_a_deadline_is_confirmed", async () => {
    const world = sampleWorld();
    world.desk.tender.confirmed = null;
    await renderApp({ world, path: OPS });
    const instant = await screen.findByLabelText<HTMLInputElement>("Date and time");
    expect(instant.value).toBe("");
    expect(screen.getByLabelText<HTMLInputElement>("Time zone of the tender").value).toBe("");
    expect(screen.getByLabelText<HTMLInputElement>("Submission method").readOnly).toBe(false);
    expect(screen.getByRole("button", { name: "Confirm deadline" })).toHaveProperty("disabled", true);
  });

  it("c_06_refuses_a_time_the_clocks_skip_and_a_zone_that_does_not_exist", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    const instant = await screen.findByLabelText("Date and time");
    const zone = screen.getByLabelText("Time zone of the tender");
    const save = screen.getByRole("button", { name: "Update deadline" });
    await user.clear(zone);
    await user.type(zone, "Lagos time");
    expect(await screen.findByText(/does not know this time zone/)).toBeTruthy();
    expect(save).toHaveProperty("disabled", true);

    await user.clear(zone);
    await user.type(zone, "Europe/London");
    fireEvent.change(instant, { target: { value: "2027-03-28T01:30" } });
    expect(await screen.findByText(/This time does not exist in London/)).toBeTruthy();
    expect(save).toHaveProperty("disabled", true);

    fireEvent.change(instant, { target: { value: "2027-10-31T01:30" } });
    expect(await screen.findByText(/this time comes twice/)).toBeTruthy();
    expect(save).toHaveProperty("disabled", false);
  });

  it("refuses a lead key-ring read and an Authority key revoke", async () => {
    const api = createApi(memoryCore(sampleWorld()).transport);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.keyRingView()).rejects.toThrow(/not_allowed/);
    await expect(leadApi.revokeKey({ keyId: ids.key.hse })).rejects.toThrow(/not_allowed/);
    await expect(api.revokeKey({ keyId: ids.key.authority })).rejects.toThrow(/not_allowed/);
    await expect(api.reassignKey({ keyId: ids.key.hse, successor: "" })).rejects.toThrow(/invalid/);
    await expect(leadApi.renameKey({ keyId: ids.key.hse, person: "Someone" })).rejects.toThrow(/not_allowed/);
    await expect(api.renameKey({ keyId: ids.key.hse, person: "" })).rejects.toThrow(/invalid/);
    await expect(api.destroyLocalData({ confirm: "no", told: 0 })).rejects.toThrow(/invalid/);
  });

  it("refuses a directory add and a lead directory read", async () => {
    const api = createApi(memoryCore(sampleWorld()).transport);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    const code = CodeSymbols.parse("4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await expect(
      api.addDirectoryDevice({
        publicKeys: "",
        keyId: ids.key.hse,
        person: null,
        role: "department_lead",
        fingerprintCode: code,
      }),
    ).rejects.toThrow(/invalid/);
    await expect(
      api.addDirectoryDevice({
        publicKeys: "{}",
        keyId: ids.key.hse,
        person: null,
        role: "auditor",
        fingerprintCode: code,
      }),
    ).rejects.toThrow(/invalid/);
    await expect(
      api.addDirectoryDevice({
        publicKeys: "{}",
        keyId: null,
        person: null,
        role: "department_lead",
        fingerprintCode: code,
      }),
    ).rejects.toThrow(/invalid/);
    await expect(leadApi.markDirectoryInactive({ deviceId: ids.key.hse })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.signDirectory()).rejects.toThrow(/not_allowed/);
    await expect(api.markDirectoryInactive({ deviceId: ids.key.authority })).rejects.toThrow(/invalid|not_allowed/);
  });

  it("fr_74_fr_10_fr_50_manages_app_lock_heritage_folders_and_success_log", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations" });

    await user.click(screen.getByRole("button", { name: "Choose folder and save" }));
    expect(await screen.findByText("Chosen folder")).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("What to do with the folder"), "exclude");
    await user.click(screen.getByRole("button", { name: "Choose folder and save" }));
    await user.click(screen.getByRole("button", { name: "Read new and changed files" }));
    expect(await screen.findAllByText(/Files read: 2\./)).toBeTruthy();

    await user.type(screen.getByLabelText("Usual hours"), "140");
    await user.type(screen.getByLabelText("Hours spent"), "28");
    await user.selectOptions(screen.getByLabelText("Outcome of this tender"), "won");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    await answer(user, "Record outcome");
    expect(await screen.findByText(/can only be Withdrawn or No bid/)).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Outcome of this tender"), "withdrawn");
    await user.type(screen.getByLabelText("What you learned"), "Withdrawn after client scope freeze");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    const question = await screen.findByRole("alertdialog", { name: "Close Coastal gas pipeline looping, Lot 3 EPC?" });
    expect(question.textContent).toContain("Outcome: Withdrawn");
    expect(question.textContent).toContain("After 90 days, KotevIQ deletes the tender on every PC.");
    await answer(user, "Cancel");
    expect(screen.queryByText("Withdrawn after client scope freeze")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    await answer(user, "Record outcome");
    expect(await screen.findByText("Withdrawn after client scope freeze")).toBeTruthy();
    const kept = await screen.findByText(/^This tender is closed\. It is kept until .+2027/);
    expect(document.activeElement).toBe(kept);
    expect(screen.queryByRole("button", { name: "Record outcome" })).toBeNull();

    await user.type(screen.getByLabelText("Set passcode (15+ characters)"), "pilot-pass-2026");
    await user.click(screen.getByRole("button", { name: "Save passcode" }));
    expect(await screen.findByText(/The passcode is set/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Lock now" }));
    expect(await screen.findByRole("heading", { level: 1, name: "KotevIQ is locked" })).toBeTruthy();
    const unlockInput = screen.getByLabelText("Enter passcode to unlock");
    await user.type(unlockInput, "wrong-code");
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    expect(await screen.findByText("Incorrect passcode.")).toBeTruthy();
    await user.clear(unlockInput);
    await user.type(unlockInput, "pilot-pass-2026");
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    expect(await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ })).toBeTruthy();
  });

  it("fr_10_a_folder_of_past_bids_leaves_the_list_after_the_person_reads_what_that_does", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    const row = () => screen.queryByText("2024-2026-EPC")?.closest("li");
    await waitFor(() => expect(row()).toBeTruthy());
    const takeOff = () => user.click(within(row() as HTMLElement).getByRole("button", { name: "Take off the list" }));

    await takeOff();
    const question = await screen.findByRole("alertdialog", { name: "Take “2024-2026-EPC” off the list?" });
    expect(question.textContent).toContain("The files themselves stay.");
    await answer(user, "Cancel");
    expect(row()).toBeTruthy();

    await takeOff();
    await answer(user, "Take off the list");
    expect(await screen.findByText("“2024-2026-EPC” is off the list.")).toBeTruthy();
    await waitFor(() => expect(row()).toBeFalsy());
    expect(document.activeElement).toBe(screen.getByRole("list", { name: "Folders of past bids" }));

    const left = screen.getByText("Personal").closest("li") as HTMLElement;
    await user.click(within(left).getByRole("button", { name: "Take off the list" }));
    const other = await screen.findByRole("alertdialog", { name: "Take “Personal” off the list?" });
    expect(other.textContent).toContain("stops leaving this folder out");
  });

  it("fr_10_a_folder_stays_left_out_when_the_person_says_no_to_the_desktop_app", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({
      path: OPS,
      world,
      around: (transport) => async (command, args) =>
        command === "remove_heritage_folder" ? world.heritageFolders.scopes : transport(command, args),
    });
    const row = (await screen.findByText("Personal", {}, COLD)).closest("li") as HTMLElement;
    await user.click(within(row).getByRole("button", { name: "Take off the list" }));
    await answer(user, "Take off the list");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(screen.queryByText("“Personal” is off the list.")).toBeNull();
    expect(screen.getByText("Personal")).toBeTruthy();
  });

  it("says_what_the_disk_refused_to_keep_and_stays_on_the_screen", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.modeB.readiness = "unconfigured";
    const { history } = await renderApp({
      path: OPS,
      world,
      around: (transport) => async (command, args) => {
        const writes = ["configure_mode_b", "record_outcome"].includes(command) || args?.action === "configure";
        if (writes) throw { code: "denied", message: "" };
        return transport(command, args);
      },
    });
    const refused = /^KotevIQ could not save this on this PC\. Check that the PC has free disk space/;
    await user.type(await screen.findByLabelText("Set passcode (15+ characters)", {}, COLD), "pilot-pass-2026");
    await user.click(screen.getByRole("button", { name: "Save passcode" }));
    await waitFor(() => expect(screen.getAllByText(refused)).toHaveLength(1));
    const drafting = within(screen.getByRole("region", { name: /^Online drafting/ }));
    await user.type(drafting.getByLabelText("Name of the provider"), "Zero-Retention Cloud");
    await user.click(drafting.getByRole("button", { name: "Save online drafting" }));
    await waitFor(() => expect(screen.getAllByText(refused)).toHaveLength(2));
    await user.type(screen.getByLabelText("Usual hours"), "140");
    await user.type(screen.getByLabelText("Hours spent"), "28");
    await user.selectOptions(screen.getByLabelText("Outcome of this tender"), "withdrawn");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    await answer(user, "Record outcome");
    await waitFor(() => expect(screen.getAllByText(refused)).toHaveLength(3));
    expect(history.location.pathname).toBe(OPS);
  });

  it("fr_80_says_that_a_long_file_takes_time_and_then_how_many_pages_nobody_could_read", async () => {
    const user = userEvent.setup();
    let finish = () => {};
    const read = new Promise<void>((resolve) => {
      finish = resolve;
    });
    await renderApp({
      path: OPS,
      files: [new File(["The bidder shall comply."], "ITT.txt")],
      around: (transport) => async (command, args) => {
        const reply = await transport(command, args);
        if (command === "choose_tender_files") {
          return (reply as object[]).map((chosen) => ({ ...chosen, file_name: "ITT.pdf" }));
        }
        if (command !== "ingest_tender_file") return reply;
        await read;
        return { ...(reply as object), requirements_added: 12, pages_unreadable: 2 };
      },
    });
    await user.click(await screen.findByRole("button", { name: "Choose files and read them" }));
    expect(await screen.findByText(/Reading file 1 of 1: ITT.pdf\. A long PDF can take several minutes/)).toBeTruthy();
    finish();
    expect(await screen.findByText(/ITT.pdf was read. Requirements found: 12/)).toBeTruthy();
    expect(
      screen.getByText("2 pages could not be read, so their requirements are missing. Check them by hand."),
    ).toBeTruthy();
    expect(screen.queryByText(/several minutes/)).toBeNull();
  });

  it("fr_23_says_before_and_after_the_close_that_only_recovery_shares_can_delete_the_tender", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.operations.retention.by_itself = false;
    await renderApp({ path: OPS, world });
    await user.type(await screen.findByLabelText("Usual hours"), "10");
    await user.type(screen.getByLabelText("Hours spent"), "5");
    await user.selectOptions(screen.getByLabelText("Outcome of this tender"), "withdrawn");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    const question = await screen.findByRole("alertdialog");
    expect(question.textContent).toContain("delete it with two recovery shares");
    await answer(user, "Record outcome");
    expect(await screen.findByText(/KotevIQ cannot delete it by itself/)).toBeTruthy();
  });

  it("fr_74_boots_directly_to_lock_screen_when_locked_and_unlocks_cleanly_in_en_and_fr", async () => {
    const user = userEvent.setup();
    for (const language of ["en", "fr"] as const) {
      const world = sampleWorld();
      world.appLockPasscode = "boot-pass-2026x";
      world.operations.app_lock = { configured: true, locked: true, timeout_minutes: 15 };
      const { missingKeys, unmount } = await renderApp({ path: "/", world, language });
      const title = language === "en" ? "KotevIQ is locked" : "KotevIQ est verrouillé";
      expect(await screen.findByRole("heading", { level: 1, name: title })).toBeTruthy();
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      const unlockLabel = language === "en" ? "Enter passcode to unlock" : "Saisir le code pour déverrouiller";
      const unlockBtn = language === "en" ? "Unlock" : "Déverrouiller";
      await user.type(screen.getByLabelText(unlockLabel), "boot-pass-2026x");
      await user.click(screen.getByRole("button", { name: unlockBtn }));
      expect(await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ })).toBeTruthy();
      unmount();
    }
  });

  it("fr_74_redirects_cleanly_on_mid_session_idle_lock_without_nested_shells_on_nav_or_mutation", async () => {
    const user = userEvent.setup();
    const navWorld = sampleWorld();
    navWorld.appLockPasscode = "idle-pass-2026x";
    navWorld.operations.app_lock = { configured: true, locked: false, timeout_minutes: 10 };
    const first = await renderApp({ path: OPS, world: navWorld });
    await screen.findByRole("heading", { level: 1, name: "Operations" });

    // Simulate idle timeout expiring before the 30s background poll runs, then opening a screen whose data
    // Operations has already read, so nothing but the route gate stands between the lock and the cache.
    navWorld.operations.app_lock.locked = true;
    await user.click(screen.getByRole("link", { name: "Readiness detail" }));
    expect(await screen.findByRole("heading", { level: 1, name: "KotevIQ is locked" })).toBeTruthy();
    expect(document.querySelectorAll("main").length).toBe(1);
    expect(screen.queryByRole("navigation")).toBeNull();
    await expectNoAxeViolations();
    await user.type(screen.getByLabelText("Enter passcode to unlock"), "idle-pass-2026x");
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    expect(await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ })).toBeTruthy();
    first.unmount();

    // Simulate idle timeout expiring before a mutation click: immediately redirects to /locked without error banner.
    const mutWorld = sampleWorld();
    mutWorld.appLockPasscode = "idle-pass-2026x";
    mutWorld.operations.app_lock = { configured: true, locked: false, timeout_minutes: 10 };
    const second = await renderApp({ path: OPS, world: mutWorld });
    await screen.findByRole("heading", { level: 1, name: "Operations" });
    mutWorld.operations.app_lock.locked = true;
    await user.click(screen.getByRole("button", { name: "Download the signed audit log" }));
    expect(await screen.findByRole("heading", { level: 1, name: "KotevIQ is locked" })).toBeTruthy();
    expect(document.querySelectorAll("main").length).toBe(1);
    expect(screen.queryByRole("navigation")).toBeNull();
    second.unmount();
  });

  it("fr_101_renders_unencrypted_disk_broken_audit_empty_alerts_locked_files_and_bid_manager_view", async () => {
    const world = sampleWorld();
    world.session.role = "bid_manager";
    world.operations.disk_encryption = { encrypted: false, method: "unencrypted-ext4", enforced: false };
    world.operations.audit_chain_valid = false;
    world.operations.in_app_alerts = [];
    world.heritageFolders.locked_files = ["Confidential_Pricing.pdf"];

    const { core } = await renderApp({ path: OPS, world });
    expect(await screen.findByText("Not encrypted")).toBeTruthy();
    expect(screen.getByText("Changed or incomplete")).toBeTruthy();
    expect(screen.getByText("No alert for this tender.")).toBeTruthy();
    expect(screen.getByText(/because they have a password/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "operations_overview")).toBe(true);
  });

  it("exercises overrideRequirement, appLock status, main intake, and role refusals through createApi", async () => {
    const world = sampleWorld();
    const itt = new File(["11.1 Contractor shall provide noise monitoring records."], "ITT.md");
    const api = createApi(memoryCore(world, async () => [itt]).transport);
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(ids.req.iso45001);

    const status = await api.appLockAction({ action: "status", passcode: null, timeoutMinutes: null });
    expect(status.configured).toBe(false);

    const chooseNo = async () => (await api.chooseTenderFiles())[0]?.file_no ?? 0;
    const fileNo = await chooseNo();
    const mainDoc = await api.ingestTenderFile({ tenderId, fileNo, amends: null });
    expect(mainDoc.requirements_added).toBe(1);
    expect(mainDoc.file_name).toBe("ITT.md");
    await expect(api.ingestTenderFile({ tenderId, fileNo, amends: null })).rejects.toThrow(/not_found/);
    await expect(api.ingestTenderFile({ tenderId, fileNo: await chooseNo(), amends: null })).rejects.toThrow(
      /already_added/,
    );

    const overridden = await api.overrideRequirement({
      tenderId,
      reqId,
      status: "met",
      reason: "Authority sighted original signed certificate",
    });
    expect(overridden.audit_chain_valid).toBe(true);

    const metAnswer = await api.interrogateTender({ tenderId, question: "ISO 9001 certificate" });
    expect(metAnswer.status).toBe("met");
    const partlyAnswer = await api.interrogateTender({ tenderId, question: "welding inspection test plan" });
    expect(partlyAnswer.status).toBe("partly_met");
    await expect(api.interrogateTender({ tenderId, question: "   " })).rejects.toThrow(/invalid/);
    await expect(api.appLockAction({ action: "configure", passcode: "123", timeoutMinutes: 10 })).rejects.toThrow(
      /invalid/,
    );
    await expect(api.saveHeritageFolder({ allow: true })).resolves.toEqual(
      expect.arrayContaining([expect.objectContaining({ display_name: "Chosen folder" })]),
    );
    await expect(
      api.ingestTenderFile({ tenderId, fileNo: await chooseNo(), amends: "not-an-id" as never }),
    ).rejects.toThrow(/invalid/);

    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.operationsOverview({ tenderId })).rejects.toThrow(/not_allowed/);
    const authFinance = await api.interrogateTender({ tenderId, question: "tax clearance" });
    expect(authFinance.status).not.toBe("not_found");
    const leadScoped = await leadApi.interrogateTender({ tenderId, question: "tax clearance" });
    expect(leadScoped.status).toBe("not_found");
    await expect(
      api.importEvalReport({
        tenderId,
        payload: JSON.stringify({
          set: "smoke",
          overall: {
            mandatory_recall: { part: 10, whole: 10 },
            decoys_not_found: { part: 3, whole: 3 },
            confident_wrong_met: 0,
          },
        }),
        mode: "keyword",
        datasetKind: "pilot",
        measuredOn: PlainDate.parse("2026-12-20"),
        medianToksHundredths: null,
        peakRssMib: null,
      }),
    ).resolves.toMatchObject({ dataset_kind: "pilot" });
    await expect(
      api.importEvalReport({
        tenderId,
        payload: "{bad",
        mode: "keyword",
        datasetKind: "pilot",
        measuredOn: PlainDate.parse("2026-12-20"),
        medianToksHundredths: null,
        peakRssMib: null,
      }),
    ).rejects.toThrow(/invalid/);
    await api.appLockAction({ action: "configure", passcode: "lock-pass-2026x", timeoutMinutes: 10 });
    await api.appLockAction({ action: "lock", passcode: null, timeoutMinutes: null });
    await expect(api.operationsOverview({ tenderId })).rejects.toThrow(/denied/);
    await expect(
      api.appLockAction({ action: "configure", passcode: "attacker-pass-2026", timeoutMinutes: 60 }),
    ).rejects.toThrow(/denied/);
    await expect(leadApi.toggleCriticalFlag({ tenderId, critical: true })).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.confirmOrChangeDeadline({
        tenderId,
        deadlineMs: Date.parse("2027-03-20T12:00:00Z"),
        tz: "UTC",
        submissionMethod: "Portal",
      }),
    ).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.recordOutcome({ tenderId, outcome: "withdrawn", debrief: "", baselineHours: 10, actualHours: 5 }),
    ).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.overrideRequirement({ tenderId, reqId, status: "met", reason: "Not allowed" }),
    ).rejects.toThrow(/not_allowed/);
    await expect(leadApi.exportAnalyticsBundle({ tenderId, format: "json" })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.saveBlindPack({ tenderId, evaluator: 1, agreedGapBp: 1_000, language: "en" })).rejects.toThrow(
      /not_allowed/,
    );
    await expect(leadApi.readBlindSheet({ tenderId })).rejects.toThrow(/not_allowed/);
    const sectionId = (await leadApi.mySection({ tenderId, sectionId: null })).section.section_id;
    await expect(
      leadApi.rateHeritageMatch({ tenderId, sectionId, contentHash: "a".repeat(64), useful: false, forgotten: true }),
    ).rejects.toThrow(/invalid/);
    await expect(
      leadApi.importEvalReport({
        tenderId,
        payload: "{}",
        mode: "keyword",
        datasetKind: "pilot",
        measuredOn: PlainDate.parse("2026-12-20"),
        medianToksHundredths: null,
        peakRssMib: null,
      }),
    ).rejects.toThrow(/not_allowed/);
  });

  it("an_03_an_09_an_19_validates_hours_renders_negative_overrun_and_records_no_bid_with_epc_metadata", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations" });

    const actualInput = screen.getByLabelText("Hours spent");
    await user.clear(actualInput);
    await user.selectOptions(screen.getByLabelText("Outcome of this tender"), "no_bid");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText(/Type whole numbers of hours/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "record_outcome_and_archive")).toBe(false);

    const baselineInput = screen.getByLabelText("Usual hours");
    await user.clear(baselineInput);
    await user.type(baselineInput, "40");
    await user.type(actualInput, "52");
    await user.type(screen.getByLabelText("Contract value band (optional)"), "$25M-$50M");
    await user.type(screen.getByLabelText("Currency (optional)"), "USD");
    await user.selectOptions(screen.getByLabelText("Reason, if lost or not bid (optional)"), "capacity");
    await user.type(screen.getByLabelText("What you learned"), "Declined due to EPC vessel conflict");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    await answer(user, "Record outcome");

    expect(await screen.findByText("-12 h overrun")).toBeTruthy();
    expect(screen.getByRole("cell", { name: "No bid / No decision" })).toBeTruthy();
    expect(screen.getByText("$25M-$50M · USD · No capacity on our side")).toBeTruthy();
  });

  it("c_13_a_standard_build_shows_nothing_of_online_drafting_and_its_core_refuses_it", async () => {
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations" });
    expect(screen.queryByRole("region", { name: /^Online drafting/ })).toBeNull();
    cleanup();
    await renderApp({ world: leadWorld() });
    await screen.findByRole("heading", { level: 1, name: "HSE section" });
    expect(screen.queryByRole("region", { name: /Draft online/ })).toBeNull();

    const api = createApi(memoryCore(sampleWorld()).transport);
    const verified = {
      modeALock: false,
      providerName: "Zero-Retention Cloud",
      baseUrl: "https://api.zero-retention.example/v1",
      model: "model",
      apiKey: "key",
      contractVerified: true,
    };
    await expect(api.configureModeB(verified)).rejects.toThrow(/refused/);
  });

  it("fr_71_fr_102_configures_mode_b_policy_validates_https_and_toggles_mode_a_lock", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.modeB.readiness = "unconfigured";
    await renderApp({ path: OPS, world });
    const panel = await screen.findByRole("region", { name: /^Online drafting/ });
    expect(within(panel).getByText("Not set up")).toBeTruthy();

    const providerInput = within(panel).getByLabelText("Name of the provider");
    const urlInput = within(panel).getByLabelText(/Address of the service/);
    const modelInput = within(panel).getByLabelText("Model name");
    const keyInput = within(panel).getByLabelText(/Key from the provider/);

    await user.type(providerInput, "Insecure HTTP");
    await user.type(urlInput, "http://public.example.com/v1");
    await user.type(modelInput, "gpt-4o-mini");
    await user.type(keyInput, "sk-test-secret");
    await user.click(within(panel).getByLabelText(/I checked the contract/));
    await user.click(within(panel).getByRole("button", { name: "Save online drafting" }));
    expect(await within(panel).findByText(/Online drafting was not saved/)).toBeTruthy();

    await user.clear(providerInput);
    await user.type(providerInput, "Zero-Retention Cloud");
    await user.clear(urlInput);
    await user.type(urlInput, "https://api.zero-retention.example/v1");
    await user.click(within(panel).getByRole("button", { name: "Save online drafting" }));
    expect(await within(panel).findByText(/Online drafting was saved/)).toBeTruthy();
    expect(await within(panel).findByText("Ready")).toBeTruthy();

    await user.click(within(panel).getByLabelText(/Never draft online/));
    await user.click(within(panel).getByRole("button", { name: "Save online drafting" }));
    expect(await within(panel).findByText("Off for this PC")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("refuses the tools for a lead and the hand-over of an empty list", async () => {
    const api = createApi(memoryCore(sampleWorld()).transport);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    const tenderId = TenderId.parse(ids.tender);
    const newDirectory = new Uint8Array([123, 125]).buffer;
    const newCode = "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S";
    await expect(api.withAuthorityVisible()).resolves.toEqual({ visible: true });
    await expect(api.installedLibrary()).resolves.toEqual({ version: 0, sources: [], newer_available: null });
    await expect(api.provenSet()).resolves.toEqual({ items: [] });
    await expect(api.provenSetArchive()).resolves.toEqual([]);
    await expect(api.searchMailArchive({ query: "ISO 14001" })).resolves.toEqual(
      expect.arrayContaining([expect.objectContaining({ subject: "Pipeline IT clarifications" })]),
    );
    await expect(api.saveProvenSetItem({ fileName: "folder/secret.pdf", note: "no" })).rejects.toThrow(/invalid/);
    await expect(api.handOverProvenSet()).rejects.toThrow(/not_found/);
    await expect(api.searchMailArchive({ query: "   " })).rejects.toThrow(/invalid/);
    await expect(leadApi.setWithAuthorityVisible({ visible: false })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.draftWinThemes({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.layoutCheck({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.winningHistory({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.submissionQuality({ tenderId })).rejects.toThrow(/not_allowed/);
    // Everybody installs the library on their own PC.
    await expect(leadApi.installLibraryFile()).resolves.toMatchObject({ version: 3 });
    await expect(api.saveProvenSetItem({ fileName: "", note: "no" })).rejects.toThrow(/invalid/);
    await expect(api.saveProvenSetItem({ fileName: "folder\\secret.pdf", note: "no" })).rejects.toThrow(/invalid/);
    await expect(leadApi.handOver({ tenderId, newDirectory, newCode })).rejects.toThrow(/not_allowed/);
    await expect(api.handOver({ tenderId, newDirectory, newCode: "short" })).rejects.toThrow(/code_mistyped/);
    await expect(leadApi.directoryView()).rejects.toThrow(/not_allowed/);
    await expect(leadApi.deliverKeys({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.reanchor({ tenderId, firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" }),
    ).rejects.toThrow(/not_allowed/);
    await expect(api.wipeHeritageIndex()).resolves.toBe(true);
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: OPS, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });

  it("fr_03_the_authority_takes_over_a_section_whose_owner_left_and_can_work_in_it", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const lead = world.desk.key_holders.find((holder) => holder.key_id === ids.key.hse);
    if (!lead) throw new Error("fixture changed");
    lead.status = "suspended";
    await renderApp({ world, path: OPS });
    const panel = await screen.findByRole("region", { name: "Who owns each section" });
    const hse = within(panel).getByRole("combobox", { name: "HSE" });
    expect(within(panel).getByText("Tunde Bakare has no PC in use. Choose someone else.")).toBeTruthy();
    expect(screen.queryByRole("link", { name: "My section" })).toBeNull();

    await user.selectOptions(hse, "Ngozi Eze");
    expect(within(panel).queryByText(/has no PC in use/)).toBeNull();
    await user.click(within(panel).getByRole("button", { name: "Save the owners" }));
    expect(await within(panel).findByText(/The owners were saved/)).toBeTruthy();
    expect(document.activeElement).toBe(within(panel).getByRole("button", { name: "Save the owners" }));

    await user.click(await screen.findByRole("link", { name: "My section" }));
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
  });

  it("c_10_once_the_authority_holds_the_draft_a_bid_manager_sees_the_owners_and_cannot_change_them", async () => {
    const world = sampleWorld();
    world.desk.tender.status = "with_authority";
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    await renderApp({ world, path: OPS });
    const panel = await screen.findByRole("region", { name: "Who owns each section" });
    expect(within(panel).getByText(/only they can move a section/)).toBeTruthy();
    expect(within(panel).getByText("Tunde Bakare")).toBeTruthy();
    expect(within(panel).queryByRole("combobox")).toBeNull();
    expect(within(panel).queryByRole("button")).toBeNull();
    await expectNoAxeViolations();
  });
});
