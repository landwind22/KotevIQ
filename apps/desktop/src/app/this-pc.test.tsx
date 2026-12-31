import { screen, waitFor, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { leadWorld, sampleWorld } from "../bindings/memory";
import { type ErrorCode, PlainDate } from "../bindings/schema";
import { expectNoAxeViolations, renderApp } from "../test/render";

const ORG = "/organisation";
const waiting = { state: "available", current_version: "0.1.0", version: "0.2.0" } as const;

describe("updates", () => {
  it("adr_0063_a_new_version_is_offered_on_every_screen_and_installs_only_when_the_person_asks", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.update = waiting;
    const { core } = await renderApp({ world, path: ORG });
    const notice = await screen.findByRole("region", { name: "KotevIQ updates" });
    expect(within(notice).getByText("KotevIQ 0.2.0 is ready to install.")).toBeTruthy();
    expect(core.calls.some((call) => call.command === "install_update")).toBe(false);
    await user.click(within(notice).getByRole("button", { name: "Install 0.2.0 and restart" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "KotevIQ updates" })).toBeNull());
    expect(core.calls.find((call) => call.command === "install_update")?.args).toEqual({ version: "0.2.0" });
    await user.click(screen.getByText("KotevIQ updates"));
    expect(screen.getByText(/Version 0.2.0 is installed. Close KotevIQ/)).toBeTruthy();
  });

  it("b8_an_update_the_vendor_did_not_sign_is_named_as_such_and_a_failed_one_can_be_tried_again", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.update = waiting;
    world.updateRefusal = "update_not_genuine";
    await renderApp({ world, path: ORG });
    const install = await screen.findByRole("button", { name: "Install 0.2.0 and restart" });
    await user.click(install);
    expect(await screen.findByText(/its signature is not the vendor's/)).toBeTruthy();
    world.updateRefusal = "unavailable";
    await user.click(install);
    expect(await screen.findByText(/The update was not installed. This version still works/)).toBeTruthy();
  });

  it("a_pc_with_no_update_server_or_no_connection_is_not_interrupted", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const { unmount } = await renderApp({ world, path: ORG });
    await user.click(await screen.findByText("KotevIQ updates"));
    expect(await screen.findByText(/It has no update server/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Check for a new version" })).toBeNull();
    unmount();

    world.update = "unavailable";
    await renderApp({ world, path: ORG });
    expect(screen.queryByRole("region", { name: "KotevIQ updates" })).toBeNull();
    await user.click(await screen.findByText("KotevIQ updates"));
    expect(await screen.findByText(/The update server did not answer/)).toBeTruthy();
    world.update = { ...waiting, state: "up_to_date", version: null };
    await user.click(screen.getByRole("button", { name: "Check for a new version" }));
    expect(await screen.findByText("This is version 0.1.0, the newest one.")).toBeTruthy();
  });
});

describe("the Reference Library of this PC", () => {
  async function library(user: UserEvent) {
    const title = await screen.findByText("Reference Library", { selector: "summary" });
    await user.click(title);
    const task = title.closest("details");
    if (!task) throw new Error("the library is not a task that opens");
    return within(task);
  }

  it("fr_94_a_lead_installs_a_library_and_reads_whose_rules_it_holds", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const search = within(await screen.findByRole("region", { name: "Search past bids" }));
    await user.type(search.getByLabelText(/Search past bids/), "ISO 45001{Enter}");
    expect(await search.findByText(/Passages found/)).toBeTruthy();
    const panel = await library(user);
    expect(panel.getByText("No library is installed on this PC.")).toBeTruthy();
    await user.click(panel.getByRole("button", { name: "Choose a library file" }));
    expect(await panel.findByText("The library was installed.")).toBeTruthy();
    expect(panel.getByText("Version 3 is installed on this PC.")).toBeTruthy();
    const sources = within(panel.getByRole("list", { name: "Sources of the library" })).getAllByRole("listitem");
    expect(sources.map((source) => source.textContent)).toEqual([
      "Local Content Act (sample)Nigeria · effective 22 Apr 2010 · licence CC-BY-4.0, allowed with attribution",
      "Guide to safety plans (sample)International · licence CC-BY-4.0, allowed with attribution",
      "Public Tenders Regulation (sample)Ghana · effective 1 Jan 2024 · licence CC-BY-4.0, allowed with attribution",
    ]);
    expect(core.calls).toContainEqual({ command: "install_library_file", args: undefined });
    // The search on the screen looks again, now with the library.
    expect(await search.findByRole("region", { name: "From the Reference Library" })).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("fr_94_a_library_that_cannot_be_read_says_so_and_can_be_asked_for_again", async () => {
    const user = userEvent.setup();
    let isDown = true;
    await renderApp({
      path: ORG,
      around: (transport) => async (command, args) => {
        if (command === "installed_library" && isDown) throw { code: "unavailable", message: "" };
        return transport(command, args);
      },
    });
    const panel = await library(user);
    expect(await panel.findByText("KotevIQ could not read which library is installed on this PC.")).toBeTruthy();
    isDown = false;
    await user.click(panel.getByRole("button", { name: "Try again" }));
    expect(await panel.findByText("No library is installed on this PC.")).toBeTruthy();
    expect(panel.getByRole("button", { name: "Choose a library file" })).toBeTruthy();
  });

  it("fr_94_a_refused_library_file_says_why_and_a_closed_dialog_says_nothing", async () => {
    const user = userEvent.setup();
    let answers: (ErrorCode | null)[] = ["invalid", "conflict", "no_vendor_key", "unavailable", null];
    await renderApp({
      path: ORG,
      around: (transport) => async (command, args) => {
        if (command !== "install_library_file") return transport(command, args);
        const [code, ...rest] = answers;
        answers = rest;
        if (code) throw { code, message: "" };
        return null;
      },
    });
    const panel = await library(user);
    for (const text of [
      "The library was not installed. Choose the file that the vendor sent, unchanged.",
      "The library was not installed. This PC already has a newer version.",
      "This build of KotevIQ cannot check a library file. Install a release version.",
      "The library was not installed. Try again.",
    ]) {
      await user.click(panel.getByRole("button", { name: "Choose a library file" }));
      expect(await panel.findByText(text)).toBeTruthy();
    }
    await user.click(panel.getByRole("button", { name: "Choose a library file" }));
    await waitFor(() => expect(panel.getByRole("alert").textContent).toBe(""));
    expect(panel.queryByText("The library was installed.")).toBeNull();
    expect(panel.getByText("No library is installed on this PC.")).toBeTruthy();
  });

  it("g_40_shows_a_newer_library_banner_and_clears_it_once_installed", async () => {
    const user = userEvent.setup();
    const world = leadWorld();
    world.libraryNotice = {
      version: 3,
      source_count: 6,
      published_on: PlainDate.parse("2026-12-31"),
      library_sha256: "a".repeat(64),
    };
    const { core } = await renderApp({ world, path: ORG });
    const banner = await screen.findByRole("region", { name: "Reference Library update" });
    expect(
      within(banner).getByText(/Reference Library version 3 \(6 sources, 31 Dec 2026\) is available/),
    ).toBeTruthy();
    expect(core.calls.some((call) => call.command === "check_library_update")).toBe(true);
    const panel = await library(user);
    expect(panel.getByText(/SHA-256 checksum prefix: aaaaaaaaaaaa/)).toBeTruthy();
    await expectNoAxeViolations();

    await user.click(panel.getByRole("button", { name: "Choose a library file" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Reference Library update" })).toBeNull());
    await user.click(panel.getByRole("button", { name: "Check for a newer library" }));
    expect(await panel.findByText("No newer library was found.")).toBeTruthy();

    world.libraryCheckFails = true;
    await user.click(panel.getByRole("button", { name: "Check for a newer library" }));
    expect(await panel.findByText("KotevIQ could not check for a newer library. Try again.")).toBeTruthy();

    await user.click(panel.getByRole("button", { name: "Choose a library file" }));
    await waitFor(() =>
      expect(panel.queryByText("KotevIQ could not check for a newer library. Try again.")).toBeNull(),
    );
  });

  it("g_40_keeps_cached_notice_visible_offline_and_pluralises_one_source", async () => {
    const world = leadWorld();
    world.libraryCheckFails = true;
    world.libraryNotice = {
      version: 2,
      source_count: 1,
      published_on: PlainDate.parse("2026-12-31"),
      library_sha256: "b".repeat(64),
    };
    await renderApp({ world, path: ORG });
    const banner = await screen.findByRole("region", { name: "Reference Library update" });
    expect(within(banner).getByText(/Reference Library version 2 \(1 source, 31 Dec 2026\) is available/)).toBeTruthy();
  });
});

describe("the diagnostic log", () => {
  it("adr_0063_the_person_reads_the_log_and_copies_it_with_the_version_on_top", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.diagnosticLines = ["2027-02-01T08:00:00Z command sync_workpack failed: unavailable"];
    await renderApp({ world, path: ORG });
    await user.click(await screen.findByText("Diagnostic log"));
    const log = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "Diagnostic log" });
    expect(log.value).toBe(`KotevIQ 0.1.0 (windows)\n${world.diagnosticLines[0]}`);
    await user.click(screen.getByRole("button", { name: "Copy the log" }));
    expect(await screen.findByText("Log copied.")).toBeTruthy();
    expect(await navigator.clipboard.readText()).toBe(log.value);
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new DOMException("no", "NotAllowedError"));
    await user.click(screen.getByRole("button", { name: "Copy the log" }));
    expect(await screen.findByText("The log was not copied. Select it and copy it by hand.")).toBeTruthy();
  });

  it("passes_axe_with_the_update_and_the_log_open_in_both_languages", async () => {
    const user = userEvent.setup();
    for (const [language, updates, log] of [
      ["en", "KotevIQ updates", "Diagnostic log"],
      ["fr", "Mises à jour de KotevIQ", "Journal de diagnostic"],
    ] as const) {
      const world = sampleWorld();
      world.update = waiting;
      const { missingKeys, unmount } = await renderApp({ world, path: ORG, language });
      await user.click(await screen.findByText(updates));
      await user.click(screen.getByText(log));
      await screen.findByRole("textbox", { name: log });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
