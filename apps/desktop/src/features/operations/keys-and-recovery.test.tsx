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

type Options = Omit<NonNullable<Parameters<typeof renderApp>[0]>, "path">;

async function open({ title, ...options }: Options & { title: string }) {
  const user = userEvent.setup();
  const { core, history } = await renderApp({ path: OPS, ...options });
  const task = await openTask(user, title);
  const typeShares = async (first: string = SHARES[0], second: string = SHARES[1]) => {
    await user.type(task.getByLabelText("First printed share"), first);
    await user.type(task.getByLabelText("Second printed share"), second);
  };
  return { user, core, history, task, typeShares };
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

  it("uc_13_says_when_some_keys_did_not_come_back", async () => {
    const { user, task, typeShares } = await open({
      title: "Get back the keys of this tender",
      around: (transport) => async (command, args) =>
        command === "recover_keys" ? { epochs: [1], refused_count: 1 } : transport(command, args),
    });
    await chooseFile(user, task.getByLabelText("Last signed directory of the old PC"));
    await user.type(task.getByLabelText("Code of the old Authority"), CODE);
    await typeShares();
    await user.click(task.getByRole("button", { name: "Get the keys back" }));
    expect(await task.findByText(/try again with two sheets of the other kit/)).toBeTruthy();
    expect(task.queryByText(/The keys are back/)).toBeNull();
  });

  const SHEETS = ["AAAAA-BBBBB-CCCCC-DDDDD-EEEEE", "FFFFF-GGGGG-HHHHH-JJJJJ-KKKKK"] as const;

  /** Makes the new kit and goes on to typing two of its sheets back. */
  async function newKit(running: Awaited<ReturnType<typeof open>>) {
    const { user, task, typeShares } = running;
    await typeShares();
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    await user.click(await task.findByRole("button", { name: "I have the three new sheets" }));
  }

  it("uc_13_says_when_the_disk_refused_to_keep_a_change_of_kit", async () => {
    const running = await open({
      title: "Change the recovery kit",
      around: (transport) => async (command, args) => {
        if (command === "change_recovery_kit") throw { code: "denied", message: "" };
        return transport(command, args);
      },
    });
    const { user, task, typeShares, history } = running;
    await newKit(running);
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/could not save this on this PC/)).toBeTruthy();
    expect(history.location.pathname).toBe(OPS);
    // The core can have put the new kit in force before that, so nobody may be told to go on with the old one.
    expect(task.getByText(/Keep the sheets of both kits/)).toBeTruthy();
    await user.click(task.getByRole("button", { name: "Show the sheets again" }));
    expect(task.queryByRole("button", { name: "Keep the old kit" })).toBeNull();
  });

  it("uc_13_keeps_both_kits_when_the_answer_to_a_change_of_kit_is_lost", async () => {
    const running = await open({
      title: "Change the recovery kit",
      around: (transport) => async (command, args) => {
        const answer = await transport(command, args);
        if (command === "change_recovery_kit") throw new Error("the window lost the answer");
        return answer;
      },
    });
    const { user, task, typeShares } = running;
    await newKit(running);
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/Keep the sheets of both kits/)).toBeTruthy();
    // The new kit is in force and no kit waits, so the core knows two old sheets no more.
    await user.clear(task.getByLabelText("First printed share"));
    await user.clear(task.getByLabelText("Second printed share"));
    await typeShares();
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/not from the kit in use/)).toBeTruthy();
    expect(task.getByText(/Keep the sheets of both kits/)).toBeTruthy();
    expect(task.queryByText(/Destroy them/)).toBeNull();
    await user.click(task.getByRole("button", { name: "Show the sheets again" }));
    expect(task.queryByRole("button", { name: "Keep the old kit" })).toBeNull();
  });

  it("uc_13_a_new_kit_is_used_only_after_two_of_its_sheets_are_typed_back", async () => {
    const { user, core, task, typeShares } = await open({ title: "Change the recovery kit" });
    await typeShares("short", "also");
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    expect(await task.findByText(/typing error/)).toBeTruthy();

    await user.clear(task.getByLabelText("First printed share"));
    await user.clear(task.getByLabelText("Second printed share"));
    await typeShares();
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    expect(await task.findByRole("heading", { name: "KotevIQ recovery sheet 3 of 3" })).toBeTruthy();
    expect(task.getByText(SHEETS[0])).toBeTruthy();
    expect(task.getAllByText("Kit 7K3QF")).toHaveLength(3);
    expect(task.getByText(/Keep the old sheets until the change is finished/)).toBeTruthy();
    expect(sent(core, "change_recovery_kit")).toBeUndefined();

    await user.click(task.getByRole("button", { name: "I have the three new sheets" }));
    expect(task.queryByText(SHEETS[0])).toBeNull();
    await typeShares(SHEETS[0], SHEETS[0]);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/These are not two different sheets of this kit/)).toBeTruthy();
    await user.click(task.getByRole("button", { name: "Show the sheets again" }));
    expect(task.getByText(SHEETS[1])).toBeTruthy();
    expect(task.queryByText(/These are not two different sheets/)).toBeNull();
    await user.click(task.getByRole("button", { name: "I have the three new sheets" }));

    await user.clear(task.getByLabelText("Second printed share"));
    await user.type(task.getByLabelText("Second printed share"), SHEETS[1]);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/Kit 7K3QF is in use, and every tender on this PC opens with it/)).toBeTruthy();
    expect(task.getByRole("button", { name: "Make a new kit" })).toBeTruthy();
    expect(task.queryByText(SHEETS[0])).toBeNull();
    expect(core.calls.filter((call) => call.command === "next_recovery_kit")).toHaveLength(2);
  });

  it("uc_13_says_to_keep_the_old_sheets_while_a_tender_still_needs_them", async () => {
    const world = sampleWorld();
    world.kitCannotReach = true;
    const running = await open({ world, title: "Change the recovery kit" });
    const { user, task, typeShares } = running;
    await newKit(running);
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/some tenders still open only with the old one. Keep the old sheets/)).toBeTruthy();
    await user.click(task.getByRole("button", { name: "Check the kit in use" }));
    expect(await task.findByText(/do not open with it yet, so keep the sheets of both kits/)).toBeTruthy();
    delete world.kitCannotReach;
    await user.click(task.getByRole("button", { name: "Check the kit in use" }));
    expect(await task.findByText(/opens with kit 7K3QF. Keep the sheets that show this code/)).toBeTruthy();
    expect(task.queryByText(/keep the sheets of both kits/)).toBeNull();
    expect(task.queryByText(/Keep the old sheets for now/)).toBeNull();
  });

  it("uc_13_says_nothing_of_the_last_change_beside_the_sheets_of_the_next", async () => {
    const running = await open({ title: "Change the recovery kit" });
    const { user, task, typeShares } = running;
    await newKit(running);
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/Keep the old sheets for now/)).toBeTruthy();
    await typeShares();
    await user.click(task.getByRole("button", { name: "Make a new kit" }));
    expect(await task.findByRole("heading", { name: "KotevIQ recovery sheet 1 of 3" })).toBeTruthy();
    expect(task.queryByText(/Keep the old sheets for now/)).toBeNull();
  });

  it("uc_13_makes_no_new_kit_while_a_check_of_the_kit_in_use_runs", async () => {
    const { user, task, typeShares } = await open({
      title: "Change the recovery kit",
      around: (transport) => (command, args) =>
        command === "rewrite_recovery_grants" ? new Promise(() => {}) : transport(command, args),
    });
    await typeShares();
    await user.click(task.getByRole("button", { name: "Check the kit in use" }));
    expect(task.getByRole<HTMLButtonElement>("button", { name: "Make a new kit" }).disabled).toBe(true);
  });

  it("uc_13_offers_no_way_back_to_the_old_kit_while_the_change_runs", async () => {
    const running = await open({
      title: "Change the recovery kit",
      around: (transport) => (command, args) =>
        command === "change_recovery_kit" ? new Promise(() => {}) : transport(command, args),
    });
    const { user, task, typeShares } = running;
    await newKit(running);
    const back = task.getByRole<HTMLButtonElement>("button", { name: "Show the sheets again" });
    expect(back.disabled).toBe(false);
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(back.disabled).toBe(true);
  });

  /** The new kit is made and printed, and then the window is closed before two of its sheets are typed back. */
  it("uc_13_the_check_names_the_kit_in_use_and_tells_nobody_to_destroy_a_sheet", async () => {
    const { user, task } = await open({ title: "Change the recovery kit" });
    await user.click(task.getByRole("button", { name: "Check the kit in use" }));
    expect(await task.findByText(/opens with kit 4M9XD. Keep the sheets that show this code/)).toBeTruthy();
    expect(task.queryByText(/destroy/i)).toBeNull();
  });

  it("uc_13_a_kit_that_a_restart_forgot_leaves_the_old_one_in_use", async () => {
    const world = sampleWorld();
    const running = await open({ world, title: "Change the recovery kit" });
    const { user, task, typeShares } = running;
    await newKit(running);
    delete world.waitingKit;
    await typeShares(...SHEETS);
    await user.click(task.getByRole("button", { name: "Start using the new kit" }));
    expect(await task.findByText(/The old sheets still work, so keep them/)).toBeTruthy();
    expect(task.getByRole("button", { name: "Make a new kit" })).toBeTruthy();
    expect(task.getByLabelText<HTMLInputElement>("First printed share").value).toBe("");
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
