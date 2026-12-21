import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { PlainDate, ReqId, TenderId } from "../../bindings/schema";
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

    await user.click(screen.getByLabelText("Treat as addendum"));
    await user.type(
      screen.getByLabelText("Document or addendum text"),
      "Clause 10.1 Bidder shall provide an environmental monitoring schedule.",
    );
    await user.click(screen.getByRole("button", { name: "Ingest and extract" }));
    expect(await screen.findAllByText(/Extracted 1 requirement\(s\)/)).toBeTruthy();

    const tzInput = screen.getByLabelText("Tender IANA time zone");
    await user.clear(tzInput);
    await user.type(tzInput, "Europe/London");
    await user.click(screen.getByRole("button", { name: "Update deadline" }));
    expect(await screen.findByText("Submission deadline updated and logged (N-02).")).toBeTruthy();
  });

  it("fr_74_fr_10_fr_50_manages_app_lock_heritage_folders_and_success_log", async () => {
    const user = userEvent.setup();
    await renderApp({ path: OPS });
    await screen.findByRole("heading", { level: 1, name: "Operations and governance" });

    const folderInput = screen.getByLabelText("Local folder path (stays on this PC)");
    await user.type(folderInput, "PastBids/2026-Offshore");
    await user.click(screen.getByRole("button", { name: "Save rule" }));
    expect(await screen.findByText("2026-Offshore")).toBeTruthy();
    await user.type(folderInput, "PastBids/2026-Offshore");
    await user.selectOptions(screen.getByLabelText("Rule"), "exclude");
    await user.click(screen.getByRole("button", { name: "Save rule" }));
    await user.click(screen.getByRole("button", { name: "Run incremental index" }));
    expect(await screen.findAllByText(/Indexed 2 file\(s\)/)).toBeTruthy();

    await user.selectOptions(screen.getByLabelText("Final outcome"), "won");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText(/only Withdrawn or No bid is allowed/)).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Final outcome"), "withdrawn");
    await user.type(screen.getByLabelText("Debrief notes"), "Withdrawn after client scope freeze");
    await user.click(screen.getByRole("button", { name: "Record outcome" }));
    expect(await screen.findByText("Withdrawn after client scope freeze")).toBeTruthy();

    await user.type(screen.getByLabelText("Set passcode (8+ characters)"), "pilot-pass-2026");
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
      world.appLockPasscode = "boot-pass-2026";
      world.operations.app_lock = { configured: true, locked: true, timeout_minutes: 15 };
      const { missingKeys, unmount } = await renderApp({ path: "/", world, language });
      const title = language === "en" ? "KotevIQ is locked" : "KotevIQ est verrouillé";
      expect(await screen.findByRole("heading", { level: 1, name: title })).toBeTruthy();
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      const unlockLabel = language === "en" ? "Enter passcode to unlock" : "Saisir le code pour déverrouiller";
      const unlockBtn = language === "en" ? "Unlock" : "Déverrouiller";
      await user.type(screen.getByLabelText(unlockLabel), "boot-pass-2026");
      await user.click(screen.getByRole("button", { name: unlockBtn }));
      expect(await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ })).toBeTruthy();
      unmount();
    }
  });

  it("fr_74_redirects_cleanly_on_mid_session_idle_lock_without_nested_shells_on_nav_or_mutation", async () => {
    const user = userEvent.setup();
    const navWorld = sampleWorld();
    navWorld.appLockPasscode = "idle-pass-2026";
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
    await user.type(screen.getByLabelText("Enter passcode to unlock"), "idle-pass-2026");
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    expect(await screen.findByRole("heading", { level: 1, name: /Coastal gas pipeline/ })).toBeTruthy();
    first.unmount();

    // Simulate idle timeout expiring before a mutation click: immediately redirects to /locked without error banner.
    const mutWorld = sampleWorld();
    mutWorld.appLockPasscode = "idle-pass-2026";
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

    const mainDoc = await api.ingestDocumentText({
      tenderId,
      fileName: "Annex_B.md",
      amends: null,
      text: "11.1 Contractor shall provide noise monitoring records.",
    });
    expect(mainDoc.requirements_added).toBe(1);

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
    await expect(api.saveHeritageFolder({ folderPath: "  ", allow: true })).rejects.toThrow(/invalid/);
    await expect(api.ingestDocumentText({ tenderId, fileName: "  ", amends: null, text: "x" })).rejects.toThrow(
      /invalid/,
    );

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
    await api.appLockAction({ action: "configure", passcode: "lock-pass-2026", timeoutMinutes: 10 });
    await api.appLockAction({ action: "lock", passcode: null, timeoutMinutes: null });
    await expect(api.operationsOverview({ tenderId })).rejects.toThrow(/denied/);
    await expect(
      api.appLockAction({ action: "configure", passcode: "attacker-2026", timeoutMinutes: 60 }),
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

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: OPS, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
