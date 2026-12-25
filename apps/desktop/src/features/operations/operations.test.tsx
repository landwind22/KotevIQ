import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { CodeSymbols, PlainDate, ReqId, TenderId } from "../../bindings/schema";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const OPS = `/tenders/${ids.tender}/operations`;

describe("Operations and governance screen", () => {
  it("fr_90_fr_30_fr_73_toggles_critical_flag_and_exports_ics_and_signed_audit_log", async () => {
    const user = userEvent.setup();
    const createUrl = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-test");
    const revokeUrl = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    await renderApp({ path: OPS });
    expect(await screen.findByRole("heading", { level: 1, name: "Operations and governance" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Critical flag: ON (full-window SMS)" }));
    expect(await screen.findByText("Critical flag disabled.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Critical flag: OFF" }));
    expect(await screen.findByText("Critical flag enabled for full-window SMS escalation.")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Download calendar (.ics)" }));
    expect(await screen.findByText("Calendar reminder file (.ics) exported.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Export signed audit log" }));
    expect(await screen.findByText("Signed hash-chained audit log exported.")).toBeTruthy();
    expect(createUrl).toHaveBeenCalledTimes(2);
    expect(revokeUrl).toHaveBeenCalledTimes(2);

    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

  it("fr_97_fr_06_c_06_answers_qa_ingests_addendum_and_updates_deadline", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    const qaInput = screen.getByLabelText("Compliance question");
    await user.type(qaInput, "ISO 45001");
    await user.click(screen.getByRole("button", { name: "Ask" }));
    expect(await screen.findByText(/Clause 6\.2\.1, page 21/)).toBeTruthy();
    await user.clear(qaInput);
    await user.type(qaInput, "quantum propulsion subsystem");
    await user.click(screen.getByRole("button", { name: "Ask" }));
    expect(await screen.findByText("No matching requirement found in this tender.")).toBeTruthy();

    expect(screen.queryByLabelText("Document or addendum text")).toBeNull();
    await user.click(screen.getByLabelText("Treat as addendum"));
    await user.click(screen.getByRole("button", { name: "Choose file and ingest" }));
    expect(await screen.findAllByText(/Extracted 1 requirement\(s\) from Addendum_1.md/)).toBeTruthy();

    const tzInput = screen.getByLabelText("Tender IANA time zone");
    await user.clear(tzInput);
    await user.type(tzInput, "Europe/London");
    await user.click(screen.getByRole("button", { name: "Update deadline" }));
    expect(await screen.findByText("Submission deadline updated and logged (N-02).")).toBeTruthy();
  });

  it("uc_13_rotates_the_tender_key_and_recovers_with_two_printed_shares", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    await user.type(
      screen.getByLabelText("Device IDs to remove for rotation, separated by commas"),
      "0192a3b4-0000-7000-8000-000000000001",
    );
    await user.click(screen.getByRole("button", { name: "Rotate tender key" }));
    expect(await screen.findByText(/Ceremony wrote event/)).toBeTruthy();
    expect(core.calls).toContainEqual({
      command: "rotate_key",
      args: { tenderId: ids.tender, removed: ["0192a3b4-0000-7000-8000-000000000001"] },
    });

    const directory = new File([new Uint8Array([123, 34, 118, 34, 58, 49, 125])], "directory.json");
    await user.upload(screen.getByLabelText("Last signed directory file"), directory);
    await user.type(screen.getByLabelText("Old Authority fingerprint code"), "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await user.type(screen.getByLabelText("First printed share"), "AAAAA-BBBBB-CCCCC-DDDDD");
    await user.type(screen.getByLabelText("Second printed share"), "EEEEE-FFFFF-GGGGG-HHHHH");
    await user.click(screen.getByRole("button", { name: "Recover keys" }));
    expect(await screen.findByText("Recovered 1 key epoch(s).")).toBeTruthy();

    await user.type(screen.getByLabelText("First printed share for kit change"), "AAAAA-BBBBB-CCCCC-DDDDD");
    await user.type(screen.getByLabelText("Second printed share for kit change"), "EEEEE-FFFFF-GGGGG-HHHHH");
    await user.click(screen.getByRole("button", { name: "Change the recovery kit" }));
    expect(await screen.findByText("The recovery kit was changed. Print the three new shares now.")).toBeTruthy();
    expect(screen.getByText("New share 1: AAAAA-BBBBB-CCCCC-DDDDD-EEEEE")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Rewrite recovery grants" }));
    expect(await screen.findByText("The recovery grants were rewritten to the current kit.")).toBeTruthy();

    await user.type(screen.getByLabelText("First printed share for early deletion"), "AAAAA-BBBBB-CCCCC-DDDDD");
    await user.type(screen.getByLabelText("Second printed share for early deletion"), "EEEEE-FFFFF-GGGGG-HHHHH");
    await user.click(screen.getByRole("button", { name: "Delete this tender" }));
    expect(await screen.findByText("The early deletion was requested.")).toBeTruthy();
  });

  it("uc_13_signs_the_directory_grants_keys_and_reanchors", async () => {
    const user = userEvent.setup();
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:kotev-directory");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    expect(await screen.findByRole("heading", { name: "Device directory" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Mark inactive" }));
    await user.click(screen.getByRole("button", { name: "Sign and download the directory" }));
    expect(await screen.findByText(/Directory serial/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Grant the keys in use to every active PC" }));
    expect(await screen.findByText("The keys in use were granted.")).toBeTruthy();
    await user.type(screen.getByLabelText("First printed share for re-anchor"), "AAAAA-BBBBB-CCCCC-DDDDD");
    await user.type(screen.getByLabelText("Second printed share for re-anchor"), "EEEEE-FFFFF-GGGGG-HHHHH");
    await user.click(screen.getByRole("button", { name: "Re-anchor" }));
    expect(await screen.findByText(/Ceremony wrote event/)).toBeTruthy();

    await user.type(screen.getByLabelText("Public keys the new PC copied"), '{{"device_id":"spare"}');
    await user.type(screen.getByLabelText("Key ID"), ids.key.finance);
    await user.type(screen.getByLabelText("Code the key holder reads aloud"), "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await user.click(screen.getByRole("button", { name: "Add this PC" }));
    expect(await screen.findByText(/Directory serial/)).toBeTruthy();
  });

  it("uc_13_revokes_a_key_and_uc_16_reassigns_a_key", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { name: "Organisation key ring" });
    await user.type(screen.getByLabelText("Successor name"), "Successor");
    await user.click(screen.getByRole("button", { name: "Reassign key" }));
    expect(await screen.findByText(/was reassigned to Successor/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Revoke key" }));
    expect(await screen.findByText(/was revoked/)).toBeTruthy();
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
    await expect(api.destroyLocalData({ confirm: "no" })).rejects.toThrow(/invalid/);
  });

  it("uc_16_renames_a_key_holder", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { name: "Organisation key ring" });
    await user.type(screen.getByLabelText("Holder name"), "Amina HSE");
    await user.click(screen.getByRole("button", { name: "Rename key" }));
    expect(await screen.findByText("Amina HSE, department_lead, active")).toBeTruthy();
    expect(await screen.findByText(/is now named Amina HSE/)).toBeTruthy();
  });

  it("refuses a directory add, a re-anchor, and a lead directory read", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { name: "Device directory" });
    await user.click(screen.getByRole("button", { name: "Add this PC" }));
    expect(await screen.findByText("The ceremony was refused.")).toBeTruthy();
    await user.type(screen.getByLabelText("First printed share for re-anchor"), "short");
    await user.type(screen.getByLabelText("Second printed share for re-anchor"), "also");
    await user.click(screen.getByRole("button", { name: "Re-anchor" }));
    expect((await screen.findAllByText("The ceremony was refused.")).length).toBeGreaterThan(1);

    const api = createApi(memoryCore(sampleWorld()).transport);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    const code = CodeSymbols.parse("4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await expect(
      api.addDirectoryDevice({ publicKeys: "", keyId: ids.key.hse, role: "department_lead", fingerprintCode: code }),
    ).rejects.toThrow(/invalid/);
    await expect(
      api.addDirectoryDevice({
        publicKeys: "{}",
        keyId: ids.key.hse,
        role: "auditor",
        fingerprintCode: code,
      }),
    ).rejects.toThrow(/invalid/);
    await expect(leadApi.markDirectoryInactive({ deviceId: ids.key.hse })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.signDirectory()).rejects.toThrow(/not_allowed/);
    await expect(api.markDirectoryInactive({ deviceId: ids.key.authority })).rejects.toThrow(/invalid|not_allowed/);
  });

  it("uc_13_shows_a_refusal_when_a_kit_change_share_is_mistyped", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    await user.type(screen.getByLabelText("First printed share for kit change"), "short");
    await user.type(screen.getByLabelText("Second printed share for kit change"), "also");
    await user.click(screen.getByRole("button", { name: "Change the recovery kit" }));
    expect(await screen.findByText("The ceremony was refused.")).toBeTruthy();
  });

  it("fr_88_shows_a_refusal_when_an_early_deletion_share_is_mistyped", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    await user.type(screen.getByLabelText("First printed share for early deletion"), "short");
    await user.type(screen.getByLabelText("Second printed share for early deletion"), "also");
    await user.click(screen.getByRole("button", { name: "Delete this tender" }));
    expect(await screen.findByText("The ceremony was refused.")).toBeTruthy();
  });

  it("fr_74_fr_10_fr_50_manages_app_lock_heritage_folders_and_success_log", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    await user.click(screen.getByRole("button", { name: "Choose folder and save" }));
    expect(await screen.findByText("Chosen folder")).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Rule"), "exclude");
    await user.click(screen.getByRole("button", { name: "Choose folder and save" }));
    await user.click(screen.getByRole("button", { name: "Run incremental index" }));
    expect(await screen.findAllByText(/Indexed 2 file\(s\)/)).toBeTruthy();

    await user.selectOptions(screen.getByLabelText("Final outcome"), "won");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText(/only Withdrawn or No bid is allowed/)).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Final outcome"), "withdrawn");
    await user.type(screen.getByLabelText("Debrief notes"), "Withdrawn after client scope freeze");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText("Withdrawn after client scope freeze")).toBeTruthy();

    await user.type(screen.getByLabelText("Set passcode (15+ characters)"), "pilot-pass-2026");
    await user.click(screen.getByRole("button", { name: "Save passcode" }));
    expect(await screen.findByText(/Passcode lock configured/)).toBeTruthy();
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
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    // Simulate idle timeout expiring before the 30s background poll runs, then clicking an uncached nav item.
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
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    mutWorld.operations.app_lock.locked = true;
    await user.click(screen.getByRole("button", { name: "Export signed audit log" }));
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
    world.operations.locked_files = ["Confidential_Pricing.pdf"];

    const { core } = await renderApp({ path: OPS, world });
    expect(await screen.findByText("Unencrypted volume")).toBeTruthy();
    expect(screen.getByText("Chain integrity error")).toBeTruthy();
    expect(screen.getByText("No in-app alerts recorded for this tender.")).toBeTruthy();
    expect(screen.getByText(/Password-protected files skipped/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "operations_overview")).toBe(true);
  });

  it("exercises overrideRequirement, appLock status, main intake, and role refusals through createApi", async () => {
    const world = sampleWorld();
    const api = createApi(memoryCore(world).transport);
    const tenderId = TenderId.parse(ids.tender);
    const reqId = ReqId.parse(ids.req.iso45001);

    const status = await api.appLockAction({ action: "status", passcode: null, timeoutMinutes: null });
    expect(status.configured).toBe(false);

    const mainDoc = await api.ingestTenderFile({ tenderId, amends: null });
    expect(mainDoc?.requirements_added).toBe(1);
    expect(mainDoc?.file_name).toBe("ITT.md");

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
    await expect(api.ingestTenderFile({ tenderId, amends: "not-an-id" as never })).rejects.toThrow();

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
          tenders: [],
          overall: {
            answers: { ok: 10, total: 10 },
            mandatory_recall: { ok: 10, total: 10 },
            decoys: { ok: 3, total: 3 },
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
    await expect(
      leadApi.importEvaluatorScorecards({ format: "csv", payload: "T1,9900,go,9900,go,true" }),
    ).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.rateHeritageMatch({ tenderId, contentHash: "a".repeat(64), useful: false, forgotten: true }),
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
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    const actualInput = screen.getByLabelText("Actual hours");
    await user.clear(actualInput);
    await user.selectOptions(screen.getByLabelText("Final outcome"), "no_bid");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText(/Enter non-negative whole numbers/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "record_outcome_and_archive")).toBe(false);

    const baselineInput = screen.getByLabelText("Baseline hours");
    await user.clear(baselineInput);
    await user.type(baselineInput, "40");
    await user.type(actualInput, "52");
    await user.type(screen.getByLabelText("Contract value band (optional)"), "$25M-$50M");
    await user.type(screen.getByLabelText("Currency (optional)"), "USD");
    await user.type(screen.getByLabelText("Loss / No-Bid reason code (optional)"), "capacity");
    await user.type(screen.getByLabelText("Debrief notes"), "Declined due to EPC vessel conflict");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));

    expect(await screen.findByText("-12 h overrun")).toBeTruthy();
    expect(screen.getByRole("cell", { name: "No bid / No decision" })).toBeTruthy();
    expect(screen.getByText("$25M-$50M · USD · capacity")).toBeTruthy();
  });

  it("fr_71_fr_102_configures_mode_b_policy_validates_https_and_toggles_mode_a_lock", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    const panel = await screen.findByRole("region", { name: /Online drafting policy/ });
    expect(within(panel).getByText("Not configured")).toBeTruthy();

    const providerInput = within(panel).getByLabelText("Provider display name");
    const urlInput = within(panel).getByLabelText(/Verified HTTPS endpoint/);
    const modelInput = within(panel).getByLabelText("Model identifier");
    const keyInput = within(panel).getByLabelText(/Provider API key/);

    await user.type(providerInput, "Insecure HTTP");
    await user.type(urlInput, "http://public.example.com/v1");
    await user.type(modelInput, "gpt-4o-mini");
    await user.type(keyInput, "sk-test-secret");
    await user.click(within(panel).getByLabelText(/No-retention & no-training contract verified/));
    await user.click(within(panel).getByRole("button", { name: "Save Mode B policy" }));
    expect(await within(panel).findByText(/Could not save Mode B policy/)).toBeTruthy();

    await user.clear(providerInput);
    await user.type(providerInput, "Zero-Retention Cloud");
    await user.clear(urlInput);
    await user.type(urlInput, "https://api.zero-retention.example/v1");
    await user.click(within(panel).getByRole("button", { name: "Save Mode B policy" }));
    expect(await within(panel).findByText(/Mode B online drafting policy updated/)).toBeTruthy();
    expect(await within(panel).findByText("Verified & ready")).toBeTruthy();

    await user.click(within(panel).getByLabelText(/Lock installation to Mode A/));
    await user.click(within(panel).getByRole("button", { name: "Save Mode B policy" }));
    expect(await within(panel).findByText("Locked to Mode A (local only)")).toBeTruthy();
    await expectNoAxeViolations();
  });

  it("manages Work Packs topology: lists, creates, and joins Work Packs by ID", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    const panel = await screen.findByRole("region", { name: /Work Packs and sync topology/ });
    expect(within(panel).getByText("Hosted encrypted Work Pack API")).toBeTruthy();

    await user.type(within(panel).getByLabelText("Tender title"), "Deepwater Subsea Tieback");
    await user.type(within(panel).getByLabelText(/Buyer/), "Atlantic Energy");
    await user.click(within(panel).getByRole("button", { name: "Create Work Pack" }));
    expect(await within(panel).findByText(/Opened Work Pack/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "create_workpack")).toBe(true);

    const joinInput = within(panel).getByLabelText(/Work Pack ID/);
    await user.type(joinInput, ids.tender);
    await user.click(within(panel).getByRole("button", { name: "Join & pull" }));
    expect(await within(panel).findByText(/Joined Work Pack/)).toBeTruthy();
    expect(core.calls.some((c) => c.command === "join_workpack")).toBe(true);
    await expectNoAxeViolations();
  });

  it("fr_87_fr_91_fr_93_fr_94_fr_96_the_operations_screen_runs_the_remaining_authority_actions", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    await user.click(screen.getByRole("button", { name: "Hide With authority from team keys" }));
    expect(await screen.findByText("Team keys see Published")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Draft win themes from this record" }));
    expect(await screen.findByText("ISO 14001 certificate is on file for this yard.")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Check layout against the tender" }));
    expect(await screen.findByText(/page_limit/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Choose and install a signed library bundle" }));
    expect(await screen.findByText(/Library version 3 is installed/)).toBeTruthy();
    expect(screen.getByText(/CC-BY-4.0/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Choose a mailbox and search" }));
    expect(await screen.findByText(/Pipeline IT clarifications/)).toBeTruthy();

    await user.type(screen.getByLabelText("Proven Set note"), "Use the 2025 yard plan");
    await user.click(screen.getByRole("button", { name: "Save Proven Set item" }));
    expect(await screen.findByText(/yard-hse-plan.pdf: Use the 2025 yard plan/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Hand over the Proven Set" }));
    expect(core.calls.some((call) => call.command === "hand_over_proven_set")).toBe(true);
    expect(core.calls.some((call) => call.command === "install_library_file")).toBe(true);
    expect(core.calls.every((call) => call.args === undefined || !("path" in (call.args ?? {})))).toBe(true);

    await user.click(screen.getByRole("button", { name: "Show With authority to team keys" }));
    expect(await screen.findByText("Team keys see With authority")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Recurring phrases from closed tenders" }));
    expect(await screen.findByText("Learning starts after ten closed tenders.")).toBeTruthy();
  });

  it("fr_51_learning_lists_recurring_phrases_after_ten_closed_tenders", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.gaps = {
      withAuthorityVisible: true,
      library: { version: 0, sources: [] },
      proven: [],
      archive: [],
      closedCount: 10,
    };
    await renderApp({ path: OPS, world });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    await user.click(screen.getByRole("button", { name: "Recurring phrases from closed tenders" }));
    expect(await screen.findByText(/kickoff/)).toBeTruthy();
  });

  it("refuses remaining gap commands for a lead and an empty proven set", async () => {
    const api = createApi(memoryCore(sampleWorld()).transport);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    const tenderId = TenderId.parse(ids.tender);
    await expect(api.withAuthorityVisible()).resolves.toEqual({ visible: true });
    await expect(api.installedLibrary()).resolves.toEqual({ version: 0, sources: [] });
    await expect(api.provenSet()).resolves.toEqual({ items: [] });
    await expect(api.provenSetArchive()).resolves.toEqual([]);
    await expect(api.learning()).resolves.toMatchObject({ ready: false });
    await expect(api.searchMailArchive({ query: "ISO 14001" })).resolves.toEqual(
      expect.arrayContaining([expect.objectContaining({ subject: "Pipeline IT clarifications" })]),
    );
    await expect(api.saveProvenSetItem({ fileName: "folder/secret.pdf", note: "no" })).rejects.toThrow(/invalid/);
    await expect(api.handOverProvenSet()).rejects.toThrow(/not_found/);
    await expect(api.searchMailArchive({ query: "   " })).rejects.toThrow(/invalid/);
    await expect(leadApi.setWithAuthorityVisible({ visible: false })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.draftWinThemes({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.layoutCheck({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(leadApi.installLibraryFile()).rejects.toThrow(/not_allowed/);
    await expect(api.saveProvenSetItem({ fileName: "", note: "no" })).rejects.toThrow(/invalid/);
    await expect(api.saveProvenSetItem({ fileName: "folder\\secret.pdf", note: "no" })).rejects.toThrow(/invalid/);
    await expect(leadApi.handOver({ tenderId, to: ids.key.authority })).rejects.toThrow(/not_allowed/);
    await expect(api.handOver({ tenderId, to: "" })).rejects.toThrow(/invalid/);
    await expect(leadApi.directoryView()).rejects.toThrow(/not_allowed/);
    await expect(leadApi.deliverKeys({ tenderId })).rejects.toThrow(/not_allowed/);
    await expect(
      leadApi.reanchor({ tenderId, firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" }),
    ).rejects.toThrow(/not_allowed/);
    await expect(api.wipeHeritageIndex()).resolves.toBe(true);
    await expect(api.installLicenceFile()).resolves.toBe("Licence installed.");
  });

  it("shows a refusal when a remaining gap command fails", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ path: OPS, world });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });
    world.operations.app_lock.locked = true;
    await user.click(screen.getByRole("button", { name: "Hide With authority from team keys" }));
    expect(await screen.findByText("The core refused this action.")).toBeTruthy();
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: OPS, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
