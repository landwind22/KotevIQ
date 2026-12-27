import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { sampleWorld } from "../bindings/memory";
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
