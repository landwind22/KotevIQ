import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CoreRefusal, createApi } from "../../bindings/api";
import { ids, memoryCore, sampleWorld } from "../../bindings/memory";
import { createSampleController } from "../../bindings/sample-scenarios";
import { TenderId } from "../../bindings/schema";
import { COLD, expectNoAxeViolations, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;
const CHOOSE = { name: "Choose files and read them" };
const file = (name: string, text = `7.1 The bidder shall keep the record of ${name}.`) => new File([text], name);

/** The lines that say what became of each file, once the last one is there. */
async function outcomes(count: number) {
  const list = await screen.findByRole("list", { name: "Files read" }, COLD);
  await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(count));
  await waitFor(() => expect(screen.getByRole("button", CHOOSE)).toHaveProperty("disabled", false));
  return within(list)
    .getAllByRole("listitem")
    .map((line) => line.textContent);
}

describe("Tender documents", () => {
  afterEach(() => vi.restoreAllMocks());

  it("fr_06_reads_several_addenda_in_the_order_of_their_names_and_says_what_became_of_each", async () => {
    const user = userEvent.setup();
    const files = [file("Addendum 10.md"), file("Drawings.pdf"), file("Addendum 2.md"), file("Empty.txt", " ")];
    const { core } = await renderApp({ path: OPS, files });
    await user.click(await screen.findByLabelText("These files are addenda", undefined, COLD));
    await user.click(screen.getByRole("button", CHOOSE));
    expect(await outcomes(4)).toEqual([
      expect.stringMatching(/^Addendum 2\.md was read as an addendum\. Requirements found: 1\./),
      expect.stringMatching(/^Addendum 10\.md was read as an addendum\./),
      expect.stringMatching(/^Drawings\.pdf was not read\. KotevIQ cannot read this type of file here\./),
      expect.stringMatching(/^Empty\.txt was not read\. Check that it opens/),
    ]);
    const reads = core.calls.filter((call) => call.command === "ingest_tender_file");
    expect(reads.map((call) => call.args?.amends)).toEqual(Array(4).fill(ids.doc.itt));
    await expectNoAxeViolations();
  });

  it("fr_06_offers_no_addendum_before_the_main_document_that_it_changes", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.readinessDetail.documents = [];
    const { core } = await renderApp({ path: OPS, world, files: [file("ITT.md")] });
    const box = await screen.findByLabelText<HTMLInputElement>("These files are addenda", undefined, COLD);
    expect(box.disabled).toBe(true);
    const hint = document.getElementById(box.getAttribute("aria-describedby") ?? "");
    expect(hint?.textContent).toMatch(/^Read the main tender document first/);
    await user.click(screen.getByRole("button", CHOOSE));
    expect(await outcomes(1)).toEqual([expect.stringMatching(/^ITT\.md was read\. Requirements found: 1\./)]);
    expect(core.calls.find((call) => call.command === "ingest_tender_file")?.args?.amends).toBeNull();
    // The main document is there now, so an addendum can follow.
    await waitFor(() => expect(box.disabled).toBe(false));
  });

  it("fr_01_a_file_with_a_password_gets_a_sentence_and_the_screen_stays", async () => {
    const user = userEvent.setup();
    const { history } = await renderApp({
      path: OPS,
      files: [file("Locked.docx"), file("Zones.md")],
      around: (transport) => async (command, args) => {
        const first = command === "ingest_tender_file" && args?.fileNo === 2;
        if (first) throw { code: "file_not_opened", message: "" };
        return transport(command, args);
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    const [locked, zones] = await outcomes(2);
    expect(locked).toMatch(/^Locked\.docx was not read\. It has a password/);
    expect(zones).toMatch(/^Zones\.md was read\./);
    expect(history.location.pathname).toBe(OPS);
  });

  it("fr_01_a_file_that_the_disk_refused_to_keep_is_named_and_ends_the_choice", async () => {
    const user = userEvent.setup();
    const { core, history } = await renderApp({
      path: OPS,
      files: [file("A.md"), file("B.md"), file("C.md")],
      around: (transport) => async (command, args) => {
        const reply = await transport(command, args);
        if (command === "ingest_tender_file" && args?.fileNo === 3) throw { code: "denied", message: "" };
        return reply;
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    const [first, second] = await outcomes(2);
    expect(first).toMatch(/^A\.md was read\./);
    expect(second).toMatch(/^B\.md was not read\./);
    expect(core.calls.filter((call) => call.command === "ingest_tender_file")).toHaveLength(2);
    expect(history.location.pathname).toBe(OPS);
  });

  it("fr_74_reads_no_further_file_once_the_app_has_locked", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const { core, history } = await renderApp({
      path: OPS,
      world,
      files: [file("A.md"), file("B.md"), file("C.md")],
      around: (transport) => async (command, args) => {
        const reply = await transport(command, args);
        if (command === "ingest_tender_file" && args?.fileNo === 3) {
          world.operations.app_lock.locked = true;
          throw { code: "denied", message: "" };
        }
        return reply;
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    await waitFor(() => expect(history.location.pathname).toBe("/locked"), COLD);
    expect(core.calls.filter((call) => call.command === "ingest_tender_file")).toHaveLength(2);
  });

  it("fr_74_the_browser_version_keeps_no_file_that_the_lock_overtook", async () => {
    const world = sampleWorld();
    const lock = (locked: boolean) => {
      world.operations.app_lock.locked = locked;
    };
    const names = () => world.readinessDetail.documents.map((document) => document.file_name);
    const before = names();
    const slow = file("A.md");
    const bytes = await slow.arrayBuffer();
    slow.arrayBuffer = async () => {
      lock(true);
      return bytes;
    };
    const api = createApi(memoryCore(world, async () => [slow, file("B.md")]).transport);
    const read = (fileNo = 0) => api.ingestTenderFile({ tenderId: TenderId.parse(ids.tender), fileNo, amends: null });
    const [first, second] = await api.chooseTenderFiles();
    await expect(read(first?.file_no)).rejects.toMatchObject({ code: "denied" });
    expect(names()).toEqual(before);

    lock(false);
    await expect(read(second?.file_no)).rejects.toMatchObject({ code: "not_found" });
    const late = memoryCore(world, async () => {
      lock(true);
      return [file("B.md")];
    });
    await expect(createApi(late.transport).chooseTenderFiles()).rejects.toMatchObject({ code: "denied" });
  });

  it("fr_74_the_browser_version_ends_a_choice_as_the_core_does", async () => {
    const world = sampleWorld();
    const choices = [[file("A.md"), file("B.md")], [], [file("C.md"), file("D.md")]];
    const api = createApi(memoryCore(world, async () => choices.shift() ?? []).transport);
    const read = (fileNo = 0) => api.ingestTenderFile({ tenderId: TenderId.parse(ids.tender), fileNo, amends: null });
    const [a, b] = await api.chooseTenderFiles();
    expect(await api.chooseTenderFiles()).toEqual([]);
    expect(await read(a?.file_no)).toMatchObject({ file_name: "A.md" });
    const [c, d] = await api.chooseTenderFiles();
    await expect(read(b?.file_no)).rejects.toMatchObject({ code: "not_found" });

    world.operations.app_lock.locked = true;
    await expect(read(c?.file_no)).rejects.toMatchObject({ code: "denied" });
    world.operations.app_lock.locked = false;
    await expect(read(d?.file_no)).rejects.toMatchObject({ code: "not_found" });
  });

  it("fr_01_the_browser_version_adds_no_file_to_a_tender_that_closed_meanwhile", async () => {
    const world = sampleWorld();
    const slow = file("A.md");
    const bytes = await slow.arrayBuffer();
    slow.arrayBuffer = async () => {
      world.desk.tender.status = "submitted";
      return bytes;
    };
    const api = createApi(memoryCore(world, async () => [slow]).transport);
    const [chosen] = await api.chooseTenderFiles();
    const before = world.readinessDetail.documents.length;
    const read = api.ingestTenderFile({
      tenderId: TenderId.parse(ids.tender),
      fileNo: chosen?.file_no ?? 0,
      amends: null,
    });
    await expect(read).rejects.toMatchObject({ code: "refused" });
    expect(world.readinessDetail.documents).toHaveLength(before);
  });

  it("fr_01_a_file_that_the_browser_cannot_read_any_more_gets_its_own_sentence", async () => {
    const user = userEvent.setup();
    const gone = file("Gone.md");
    gone.arrayBuffer = () => Promise.reject(new DOMException("The file was moved", "NotFoundError"));
    await renderApp({ path: OPS, files: [gone, file("ITT.md")] });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    const [first, second] = await outcomes(2);
    expect(first).toMatch(/^Gone\.md was not read\. It has a password, or this PC does not let KotevIQ open it/);
    expect(second).toMatch(/^ITT\.md was read\./);
  });

  it("fr_01_a_selection_that_does_not_open_says_so_and_can_be_tried_again", async () => {
    const user = userEvent.setup();
    let opens = false;
    await renderApp({
      path: OPS,
      files: [file("ITT.md")],
      around: (transport) => async (command, args) => {
        if (command === "choose_tender_files" && !opens) throw new CoreRefusal(command, "unavailable");
        return transport(command, args);
      },
    });
    const button = await screen.findByRole("button", CHOOSE, COLD);
    await user.click(button);
    expect(await screen.findByText("The file selection did not open. Try again.")).toBeTruthy();
    opens = true;
    await user.click(button);
    expect(await outcomes(1)).toEqual([expect.stringMatching(/^ITT\.md was read\./)]);
    expect(screen.queryByText("The file selection did not open. Try again.")).toBeNull();
  });

  it("fr_01_a_submitted_tender_takes_no_more_documents_and_says_why", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.desk.tender.status = "submitted";
    await renderApp({ path: OPS, world, files: [file("Late.md")] });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    expect(await outcomes(1)).toEqual([
      expect.stringMatching(/^Late\.md was not read\. The bid of this tender was sub/),
    ]);
  });

  it("fr_01_an_open_selection_allows_no_second_one_even_after_a_visit_to_another_screen", async () => {
    const user = userEvent.setup();
    let pick = () => {};
    const open = new Promise<void>((resolve) => {
      pick = resolve;
    });
    const { core, history } = await renderApp({
      path: OPS,
      files: [file("ITT.md")],
      around: (transport) => async (command, args) => {
        if (command === "choose_tender_files") await open;
        return transport(command, args);
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    history.push(`/tenders/${ids.tender}/readiness`);
    await screen.findByRole("heading", { level: 1, name: /Readiness/ }, COLD);
    history.push(OPS);
    expect(await screen.findByRole("button", CHOOSE, COLD)).toHaveProperty("disabled", true);
    pick();
    expect(await outcomes(1)).toEqual([expect.stringMatching(/^ITT\.md was read\./)]);
    expect(core.calls.filter((call) => call.command === "ingest_tender_file")).toHaveLength(1);
  });

  it("fr_74_a_choice_from_before_the_lock_reads_no_further_file_and_leaves_the_next_choice_alone", async () => {
    const user = userEvent.setup();
    const passcode = "pilot-pass-2026";
    const world = sampleWorld();
    world.appLockPasscode = passcode;
    world.operations.app_lock = { configured: true, locked: false, timeout_minutes: 15 };
    let finish = () => {};
    const held = new Promise<void>((resolve) => {
      finish = resolve;
    });
    let reads = 0;
    const { history } = await renderApp({
      path: OPS,
      world,
      files: [file("Volume 1.md"), file("Volume 2.md")],
      around: (transport) => async (command, args) => {
        const isFirst = command === "ingest_tender_file" && ++reads === 1;
        const reply = await transport(command, args);
        if (isFirst) await held;
        return reply;
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    await screen.findByText(/^Reading file 1 of 2: Volume 1\.md\./, undefined, COLD);

    world.operations.app_lock.locked = true;
    history.push("/locked");
    await user.type(await screen.findByLabelText("Enter passcode to unlock", undefined, COLD), passcode);
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    await waitFor(() => expect(history.location.pathname).not.toBe("/locked"), COLD);
    history.push(OPS);
    // The core still reads the first file of the old choice. The new choice shows only its own two.
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    const own = [
      expect.stringMatching(/^Volume 1\.md was already added/),
      expect.stringMatching(/^Volume 2\.md was read/),
    ];
    expect(await outcomes(2)).toEqual(own);
    finish();
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(await outcomes(2)).toEqual(own);
    expect(reads).toBe(3);
  });

  it("fr_01_a_cancelled_selection_changes_nothing", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    const button = await screen.findByRole("button", CHOOSE, COLD);
    await user.click(button);
    await waitFor(() => expect(core.calls.some((call) => call.command === "choose_tender_files")).toBe(true));
    await waitFor(() => expect(button).toHaveProperty("disabled", false));
    expect(screen.queryByRole("list", { name: "Files read" })).toBeNull();
    expect(core.calls.some((call) => call.command === "ingest_tender_file")).toBe(false);
  });

  it("fr_01_keeps_reading_and_says_so_after_a_visit_to_another_screen", async () => {
    const user = userEvent.setup();
    let finish = () => {};
    const held = new Promise<void>((resolve) => {
      finish = resolve;
    });
    const { history } = await renderApp({
      path: OPS,
      files: [file("Volume 1.md"), file("Volume 2.md")],
      around: (transport) => async (command, args) => {
        if (command === "ingest_tender_file" && args?.fileNo === 3) await held;
        return transport(command, args);
      },
    });
    await user.click(await screen.findByRole("button", CHOOSE, COLD));
    await screen.findByText(/^Reading file 2 of 2: Volume 2\.md\./, undefined, COLD);
    history.push(`/tenders/${ids.tender}/readiness`);
    await screen.findByRole("heading", { level: 1, name: /Readiness/ }, COLD);
    history.push(OPS);
    expect(await screen.findByText(/^Reading file 2 of 2: Volume 2\.md\./, undefined, COLD)).toBeTruthy();
    expect(screen.getByRole("button", CHOOSE)).toHaveProperty("disabled", true);
    finish();
    expect(await outcomes(2)).toEqual([expect.stringMatching(/^Volume 1/), expect.stringMatching(/^Volume 2/)]);
  });
});

describe("The file selection of the browser version", () => {
  const choose = () => createSampleController().transport("choose_tender_files");
  const input = () => document.querySelector<HTMLInputElement>("input[type=file]");

  it("fr_01_opens_the_browsers_own_selection_for_several_files_and_leaves_nothing_behind", async () => {
    const click = vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(() => {});
    const answer = choose();
    await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
    const opened = input();
    if (!opened) throw new Error("no file selection opened");
    expect([opened.multiple, opened.accept.includes(".pdf")]).toEqual([true, true]);
    await userEvent.upload(opened, [file("Addendum 1.md"), file("Addendum 2.pdf")]);
    expect(await answer).toMatchObject([{ file_name: "Addendum 1.md" }, { file_name: "Addendum 2.pdf" }]);
    expect(input()).toBeNull();
  });

  it("fr_01_answers_no_file_when_the_user_cancels", async () => {
    vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(() => {});
    const answer = choose();
    await waitFor(() => expect(input()).not.toBeNull());
    input()?.dispatchEvent(new Event("cancel"));
    expect(await answer).toEqual([]);
    expect(input()).toBeNull();
  });
});
