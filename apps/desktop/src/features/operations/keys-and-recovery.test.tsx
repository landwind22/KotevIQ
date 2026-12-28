import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, type MemoryWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { answer, expectNoAxeViolations, openTask, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;
const CODE = "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S";
const SHARES = ["AAAAA-BBBBB-CCCCC-DDDDD", "EEEEE-FFFFF-GGGGG-HHHHH"] as const;

/** The sample directory: Ngozi Eze's Authority PC and Tunde Bakare's PC. */
async function listedPcs(world: MemoryWorld) {
  const { devices } = await createApi(memoryCore(world).transport).directoryView();
  const [authority, hse] = devices;
  if (!authority || !hse || !world.directory) throw new Error("fixture changed");
  return { authority: authority.device_id, hse: hse.device_id, directory: world.directory };
}

async function open({ world = sampleWorld(), title }: { world?: MemoryWorld; title: string }) {
  const user = userEvent.setup();
  const { core } = await renderApp({ world, path: OPS });
  const task = await openTask(user, title);
  const typeShares = async (first: string = SHARES[0], second: string = SHARES[1]) => {
    await user.type(task.getByLabelText("First printed share"), first);
    await user.type(task.getByLabelText("Second printed share"), second);
  };
  return { user, core, task, typeShares };
}

/** Chooses a file. The form then skips its own check, because jsdom cannot see a file that user-event chose. */
async function chooseFile(user: UserEvent, input: HTMLElement) {
  await user.upload(input, new File(["{}"], "directory.json"));
  const form = input.closest("form");
  if (!form) throw new Error("the file is not in a form");
  form.noValidate = true;
}

const sent = (core: Awaited<ReturnType<typeof renderApp>>["core"], command: string) =>
  core.calls.find((call) => call.command === command)?.args;

describe("Keys and recovery", () => {
  it("uc_13_names_the_lost_pc_by_its_person_and_sends_the_time_of_loss_from_the_users_own_clock", async () => {
    const world = sampleWorld();
    const { authority } = await listedPcs(world);
    const { user, core, task } = await open({ world, title: "Report a lost or stolen Authority PC" });
    const lost = await task.findByRole("combobox", { name: "Lost PC" });
    await user.selectOptions(lost, await within(lost).findByRole("option", { name: /^Ngozi Eze, Authority \(PC …/ }));
    await user.selectOptions(task.getByRole("combobox", { name: "New Authority PC" }), "A PC that is not in this list");
    await user.type(task.getByLabelText("ID of that PC"), "0192a3b4-0000-7000-8000-000000000002");
    fireEvent.change(task.getByLabelText("When it was lost"), { target: { value: "2026-07-20T18:15" } });
    await user.click(task.getByRole("button", { name: "Get the code" }));
    expect(await task.findByText(CODE)).toBeTruthy();
    expect(sent(core, "take_over_proposal")).toMatchObject({
      lost: authority,
      successor: "0192a3b4-0000-7000-8000-000000000002",
      lostAt: Date.parse("2026-07-20T17:15:00Z"),
    });
    expect(task.getByText("This PC saw no other new PC after the loss.")).toBeTruthy();
  });

  it("uc_13_lists_the_pcs_first_seen_after_the_loss_and_warns_about_a_clock_change", async () => {
    const world = sampleWorld();
    const { authority, hse } = await listedPcs(world);
    world.takeOverReview = [hse, "0192a3b4-0000-7000-8000-00000000000f"];
    const { user, task } = await open({ world, title: "Report a lost or stolen Authority PC" });
    await task.findAllByRole("option", { name: /^Ngozi Eze/ });
    await user.selectOptions(task.getByRole("combobox", { name: "Lost PC" }), authority);
    await user.selectOptions(task.getByRole("combobox", { name: "New Authority PC" }), authority);
    const lostAt = task.getByLabelText("When it was lost");
    const button = task.getByRole("button", { name: "Get the code" });
    fireEvent.change(lostAt, { target: { value: "2026-03-29T01:30" } });
    expect(await task.findByText(/This time does not exist in London/)).toBeTruthy();
    expect(button).toHaveProperty("disabled", true);
    fireEvent.change(lostAt, { target: { value: "2026-10-25T01:30" } });
    expect(await task.findByText(/this time comes twice/)).toBeTruthy();
    await user.click(button);
    expect(await task.findByRole("heading", { level: 4, name: "PCs to check together" })).toBeTruthy();
    const rows = task.getAllByRole("listitem").map((row) => row.textContent);
    expect(rows[0]).toMatch(/^Tunde Bakare/);
    // A PC the directory lacks has no name to show.
    expect(rows[1]).toBe("0192a3b4-0000-7000-8000-00000000000f");
    await expectNoAxeViolations();
  });

  it("uc_13_hands_over_to_the_pc_that_signed_the_file_and_only_after_the_confirmation", async () => {
    const { user, core, task } = await open({ title: "Hand over to a new Authority PC" });
    await chooseFile(user, task.getByLabelText("Signed directory from the new PC"));
    await user.type(task.getByLabelText("Code of the new Authority"), CODE);
    const handOver = task.getByRole("button", { name: "Hand over" });
    await user.click(handOver);
    await screen.findByRole("alertdialog", { name: "Hand over this tender?" });
    // The safe answer takes the focus, so Enter by habit changes nothing.
    expect(document.activeElement?.textContent).toBe("Cancel");
    await expectNoAxeViolations();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(sent(core, "hand_over")).toBeUndefined();
    expect(document.activeElement).toBe(handOver);

    await user.click(handOver);
    await answer(user, "Hand over");
    expect(await task.findByText("Done, and sent to the other PCs.")).toBeTruthy();
    expect(sent(core, "hand_over")).toMatchObject({ tenderId: ids.tender, newCode: CODE });
  });

  it("uc_13_says_that_a_code_was_mistyped_and_keeps_the_task_open", async () => {
    const { user, task } = await open({ title: "Hand over to a new Authority PC" });
    await chooseFile(user, task.getByLabelText("Signed directory from the new PC"));
    await user.type(task.getByLabelText("Code of the new Authority"), "4F7KQ");
    await user.click(task.getByRole("button", { name: "Hand over" }));
    await answer(user, "Hand over");
    expect(await task.findByText(/A code or a share has a typing error/)).toBeTruthy();
    expect(task.getByLabelText<HTMLInputElement>("Code of the new Authority").value).toBe("4F7KQ");
  });

  it("uc_13_offers_only_unused_pcs_to_shut_out_and_names_them_before_it_changes_the_key", async () => {
    const world = sampleWorld();
    const { hse, directory } = await listedPcs(world);
    for (const pc of directory.devices) if (pc.device_id === hse) pc.status = "inactive";
    const { user, core, task } = await open({ world, title: "Shut a PC out of this tender" });
    const choice = await task.findByRole("checkbox", { name: /^Tunde Bakare, .*no longer used\)$/ });
    expect(task.getAllByRole("checkbox")).toHaveLength(1);
    await user.click(choice);
    await user.click(task.getByRole("button", { name: "Change the key of this tender" }));
    const question = await screen.findByRole("alertdialog", { name: "Change the key of this tender?" });
    expect(question.textContent).toContain("Shut out: Tunde Bakare");
    await answer(user, "Change the key of this tender");
    expect(await task.findByText("Done, and sent to the other PCs.")).toBeTruthy();
    expect(sent(core, "rotate_key")).toEqual({ tenderId: ids.tender, removed: [hse] });
  });

  it("uc_13_says_what_comes_first_when_every_pc_is_still_in_use", async () => {
    const { user, task } = await open({ title: "Shut a PC out of this tender" });
    expect(await task.findByText(/first stop using it on the Organisation screen/)).toBeTruthy();
    await user.click(task.getByRole("button", { name: "Change the key of this tender" }));
    expect((await screen.findByRole("alertdialog")).textContent).toContain("No PC is shut out.");
  });

  it("uc_13_takes_over_only_when_the_lost_pc_is_named", async () => {
    const world = sampleWorld();
    const { hse } = await listedPcs(world);
    const { user, core, task, typeShares } = await open({ world, title: "Take over from the lost PC" });
    await user.type(task.getByLabelText("Code your colleague reads aloud"), CODE);
    await typeShares();
    const takeOver = task.getByRole("button", { name: "Take over" });
    await user.click(takeOver);
    expect(await task.findByText("Choose at least the lost PC.")).toBeTruthy();
    expect(screen.queryByRole("alertdialog")).toBeNull();

    // The one active Authority in the directory is this PC, which cannot remove itself.
    expect(task.queryByRole("checkbox", { name: /Ngozi Eze/ })).toBeNull();
    await user.click(await task.findByRole("checkbox", { name: /Tunde Bakare/ }));
    const lost = "0192a3b4-0000-7000-8000-000000000001";
    await user.type(task.getByLabelText("IDs of other PCs, separated by commas (optional)"), `${lost}, `);
    await user.click(takeOver);
    expect((await screen.findByRole("alertdialog")).textContent).toContain(lost);
    await answer(user, "Take over");
    expect(await task.findByText("Done, and sent to the other PCs.")).toBeTruthy();
    expect(sent(core, "take_over")).toMatchObject({ keepCode: CODE, removed: [hse, lost], firstShare: SHARES[0] });
    expect(task.getByLabelText<HTMLInputElement>("First printed share").value).toBe("");
  });

  it("uc_13_gets_the_keys_back_with_two_printed_shares", async () => {
    const { user, core, task, typeShares } = await open({ title: "Get back the keys of this tender" });
    await chooseFile(user, task.getByLabelText("Last signed directory of the old PC"));
    await user.type(task.getByLabelText("Code of the old Authority"), CODE);
    await typeShares();
    await user.click(task.getByRole("button", { name: "Get the keys back" }));
    expect(await task.findByText("The keys are back. This PC can open the tender.")).toBeTruthy();
    expect(sent(core, "recover_keys")).toMatchObject({ oldCode: CODE, firstShare: SHARES[0], secondShare: SHARES[1] });
  });

  it("uc_13_says_when_the_disk_refused_to_keep_a_change_of_kit", async () => {
    const user = userEvent.setup();
    const { history } = await renderApp({
      path: OPS,
      around: (transport) => async (command, args) => {
        if (command === "change_recovery_kit") throw { code: "denied", message: "" };
        return transport(command, args);
      },
    });
    const task = await openTask(user, "Change the recovery kit");
    await user.type(task.getByLabelText("First printed share"), SHARES[0]);
    await user.type(task.getByLabelText("Second printed share"), SHARES[1]);
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    await answer(user, "Make a new kit");
    expect(await task.findByText(/could not save this on this PC/)).toBeTruthy();
    expect(history.location.pathname).toBe(OPS);
  });

  it("uc_13_shows_three_new_shares_after_a_change_of_kit_and_refuses_a_mistyped_one", async () => {
    const { user, core, task, typeShares } = await open({ title: "Change the recovery kit" });
    await typeShares("short", "also");
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    await answer(user, "Make a new kit");
    expect(await task.findByText(/typing error/)).toBeTruthy();
    expect(task.queryByText("New share 1")).toBeNull();

    await user.clear(task.getByLabelText("First printed share"));
    await user.clear(task.getByLabelText("Second printed share"));
    await typeShares();
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    await answer(user, "Make a new kit");
    expect(await task.findByText(/Print or write down the three new shares now/)).toBeTruthy();
    expect(task.queryByText(/typing error/)).toBeNull();
    expect(task.getByText("New share 1").nextElementSibling?.textContent).toBe("AAAAA-BBBBB-CCCCC-DDDDD-EEEEE");
    expect(task.getByText("New share 3")).toBeTruthy();
    await user.click(task.getByRole("button", { name: "Finish the change of kit" }));
    expect(await task.findByText("Every tender on this PC now uses the new kit.")).toBeTruthy();
    expect(core.calls.some((call) => call.command === "rewrite_recovery_grants")).toBe(true);
  });

  it("fr_88_deletes_a_tender_early_only_after_the_confirmation_names_it", async () => {
    const running = await open({ title: "Delete this tender now" });
    expect(running.task.getByText(/First record its outcome under Outcomes of tenders/)).toBeTruthy();
    expect(running.task.queryByRole("button")).toBeNull();
    cleanup();

    const world = sampleWorld();
    world.desk.tender.status = "closed";
    world.desk.tender.outcome = "lost";
    const { user, core, task, typeShares } = await open({ world, title: "Delete this tender now" });
    await typeShares();
    await user.click(task.getByRole("button", { name: "Delete this tender" }));
    await screen.findByRole("alertdialog", { name: "Delete Coastal gas pipeline looping, Lot 3 EPC on every PC?" });
    await answer(user, "Cancel");
    expect(sent(core, "request_early_shred")).toBeUndefined();
    await user.click(task.getByRole("button", { name: "Delete this tender" }));
    await answer(user, "Delete this tender");
    expect(await task.findByText(/The deletion was requested/)).toBeTruthy();
  });

  it("uc_13_sends_the_keys_and_continues_from_a_backup", async () => {
    const { user, core, task } = await open({ title: "Give a new PC the keys of this tender" });
    await user.click(task.getByRole("button", { name: "Send the keys to every PC in use" }));
    expect(await task.findByText("The keys were sent. Each PC gets them with its next sync.")).toBeTruthy();
    const backup = await openTask(user, "Continue after this PC was restored from a backup");
    await user.type(backup.getByLabelText("First printed share"), SHARES[0]);
    await user.type(backup.getByLabelText("Second printed share"), SHARES[1]);
    await user.click(backup.getByRole("button", { name: "Continue from the backup" }));
    expect(await backup.findByText("Done, and sent to the other PCs.")).toBeTruthy();
    expect(sent(core, "reanchor")).toMatchObject({ firstShare: SHARES[0] });
  });

  it("uc_13_a_bid_manager_can_report_a_loss_and_do_nothing_else_with_the_keys", async () => {
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    await renderApp({ world, path: OPS });
    const panel = await screen.findByRole("region", { name: "Keys and recovery" });
    const tasks = within(panel).getAllByRole("heading", { level: 3 });
    expect(tasks.map((task) => task.textContent)).toEqual(["Report a lost or stolen Authority PC"]);
  });
});
