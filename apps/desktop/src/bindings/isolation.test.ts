import { describe, expect, it } from "vitest";
import hookSource from "../../isolation/index.js?raw";

type Message = { cmd: string; payload?: unknown };
type Hook = (message: Message) => Message;

// The isolation app is a plain script that sets a global, so the test runs it the same way.
new Function(hookSource)();
const hook = (window as unknown as { __TAURI_ISOLATION_HOOK__: Hook }).__TAURI_ISOLATION_HOOK__;
const tenderId = "82741580994927f847bf653b6b0092409909374dcd16cc2fb9e2d7aad3be8676";
const docId = "01a0c450-6c0a-700a-8000-00000000000a";
const sectionId = "01a0c450-6c3d-703d-8000-00000000003d";

describe("the isolation hook", () => {
  it("passes the app's commands with exactly their arguments", () => {
    for (const message of [
      { cmd: "session", payload: {} },
      { cmd: "authority_desk", payload: { tenderId } },
      { cmd: "open_source", payload: { docId, page: 3 } },
      { cmd: "render_source_crop", payload: { docId, page: 3, bbox: [100, 200, 900, 400], maxWidth: 960 } },
      { cmd: "render_source_crop", payload: { docId, page: 3, bbox: [0, 0, 10_000, 10_000], maxWidth: null } },
      { cmd: "plugin:updater|check", payload: { anything: "the capability decides" } },
    ]) {
      expect(hook(message)).toEqual(message);
    }
  });

  it("c_19_reroutes_a_call_that_carries_a_path_or_an_unknown_argument", () => {
    expect(hook({ cmd: "my_section", payload: { tenderId, sectionId: null } }).cmd).toBe("my_section");
    for (const payload of [
      { tenderId: "C:\\Users\\lead\\Bids\\ITT.pdf", sectionId: null },
      { tenderId, sectionId: "/home/lead/itt.pdf" },
      { tenderId, sectionId, file_path: "/home/lead/itt.pdf" },
      {},
      { tenderId },
      { tenderId: tenderId.toUpperCase(), sectionId },
      { tenderId: docId, sectionId },
    ]) {
      expect(hook({ cmd: "my_section", payload }).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "open_source", payload: { docId, page: 0 } }).cmd).toBe("refused_by_isolation");
    for (const payload of [
      { docId, page: 1, bbox: [500, 100, 500, 200], maxWidth: 960 },
      { docId, page: 1, bbox: [0, 0, 10_001, 200], maxWidth: 960 },
      { docId, page: 1, bbox: [0, 0, 100, 200], maxWidth: 32 },
      { docId, page: 1, bbox: [0, 0, 100, 200], maxWidth: 1_601 },
      { docId, page: 1, bbox: [0, 0, 100, 200], maxWidth: 960, path: "/secret.pdf" },
    ]) {
      expect(hook({ cmd: "render_source_crop", payload }).cmd).toBe("refused_by_isolation");
    }
    const counting = { importance: "critical", needs_document: true, applies: true };
    for (const wrong of [
      null,
      { ...counting, importance: "vital" },
      { ...counting, applies: "no" },
      { ...counting, x: 1 },
    ]) {
      const ruling = { tenderId, reqId: docId, counting: wrong, reason: "Clause 4 says so" };
      expect(hook({ cmd: "rule_on_counting", payload: ruling }).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "open_source", payload: { docId: tenderId, page: 3 } }).cmd).toBe("refused_by_isolation");
    expect(
      hook({
        cmd: "save_notification_routes",
        payload: {
          smtpHost: "smtp.example.org",
          smtpPort: 587,
          smtpUser: "alerts",
          smtpPass: "secret-pass",
          smtpFrom: "alerts@example.org",
          ntfyUrl: "https://ntfy.example.org",
          ntfyToken: "token",
          smsUrl: "http://192.168.1.20:8080",
          smsUser: "sms",
          smsPass: "sms-pass",
          modemPort: "/dev/ttyUSB0",
        },
      }).cmd,
    ).toBe("refused_by_isolation");
    expect(
      hook({ cmd: "ingest_tender_file", payload: { tenderId, fileNo: 1, amends: null, path: "/home/lead/itt.pdf" } })
        .cmd,
    ).toBe("refused_by_isolation");
    expect(hook({ cmd: "ingest_document_text", payload: { tenderId, amends: null } }).cmd).toBe("refused_by_isolation");
    expect(hook({ cmd: "save_heritage_folder", payload: { folderPath: "/home/lead/PastBids", allow: true } }).cmd).toBe(
      "refused_by_isolation",
    );
    expect(hook({ cmd: "install_library_file", payload: { path: "/home/lead/library.json" } }).cmd).toBe(
      "refused_by_isolation",
    );
    expect(
      hook({ cmd: "search_mail_archive", payload: { query: "ISO 14001", path: "/home/lead/bids.mbox" } }).cmd,
    ).toBe("refused_by_isolation");
  });

  const fingerprintCode = "6T65MQW1FSRHSX74EX1GVZ1K90DXSS00";
  const directory = [123, 34, 118, 34, 58, 49, 125];

  it("adr_0039_passes_the_enrolment_commands_with_directory_bytes_and_a_32_symbol_code", () => {
    for (const message of [
      { cmd: "this_pc", payload: {} },
      { cmd: "pin_authority", payload: { directory, fingerprintCode } },
      { cmd: "pin_authority", payload: { directory, fingerprintCode: fingerprintCode.toLowerCase() } },
      { cmd: "pin_authority", payload: { directory: new Array(64 * 1024).fill(0), fingerprintCode } },
    ]) {
      expect(hook(message)).toEqual(message);
    }
  });

  it("adr_0039_reroutes_a_directory_that_is_not_bytes_or_is_over_64_kib_and_a_code_of_another_shape", () => {
    for (const payload of [
      { directory: new Array(64 * 1024 + 1).fill(0), fingerprintCode },
      { directory: [...directory, 256], fingerprintCode },
      { directory: [...directory, -1], fingerprintCode },
      { directory: [...directory, 1.5], fingerprintCode },
      { directory: "eyJ2IjoxfQ==", fingerprintCode },
      { directory: new Uint8Array(directory), fingerprintCode },
      { directory, fingerprintCode: `${fingerprintCode}0` },
      { directory, fingerprintCode: fingerprintCode.slice(1) },
      { directory, fingerprintCode: "6T65M-QW1FS-RHSX7-4EX1G-VZ1K9-0DXSS-00" },
      { directory, fingerprintCode: "C:\\Users\\lead\\directory.json" },
      { directory },
      { directory, fingerprintCode, path: "/home/lead/directory.json" },
    ]) {
      expect(hook({ cmd: "pin_authority", payload }).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "this_pc", payload: { fingerprintCode } }).cmd).toBe("refused_by_isolation");
  });

  it("passes the extended workspace, polish, readiness, alerts, and metrics commands and refuses bad payloads", () => {
    const contentHash = "a".repeat(64);
    for (const message of [
      { cmd: "readiness_detail", payload: { tenderId } },
      { cmd: "final_polish", payload: { tenderId } },
      {
        cmd: "decide_suggestion",
        payload: { tenderId, suggestionId: docId, accepted: true, reason: "The draft names no certificate" },
      },
      { cmd: "decide_suggestion", payload: { tenderId, suggestionId: docId, accepted: false, reason: "" } },
      { cmd: "change_trace", payload: { tenderId } },
      { cmd: "draft_suggestion", payload: { tenderId, reqId: docId } },
      { cmd: "take_back_suggestion", payload: { tenderId, suggestionId: docId } },
      { cmd: "release_bid", payload: { tenderId } },
      { cmd: "review_release", payload: { tenderId, sectionId, approvalId: docId, accepted: false } },
      { cmd: "save_bid_pack", payload: { tenderId } },
      { cmd: "alerts_delivery", payload: { tenderId } },
      { cmd: "notification_settings", payload: {} },
      { cmd: "sms_enabled", payload: {} },
      { cmd: "set_sms_enabled", payload: { enabled: true } },
      { cmd: "standby_pc", payload: {} },
      { cmd: "set_standby_pc", payload: { deviceId: null } },
      {
        cmd: "save_notification_settings",
        payload: {
          email: "authority@example.test",
          pushEndpoint: "kotev-authority",
          smsNumber: "+2348005550101",
          timeZone: "Africa/Lagos",
          bidManager: false,
        },
      },
      { cmd: "pilot_metrics", payload: { tenderId } },
      { cmd: "heritage_search", payload: { tenderId, query: "ISO 45001" } },
      { cmd: "offered_passages", payload: { tenderId } },
      {
        cmd: "offer_passage",
        payload: {
          tenderId,
          reqId: docId,
          contentHash: "b".repeat(64),
          passageHash: "c".repeat(64),
          note: "The latest one",
        },
      },
      { cmd: "withdraw_offer", payload: { tenderId, offerId: docId } },
      { cmd: "update_requirement_status", payload: { tenderId, reqId: docId, status: "partly_met" } },
      {
        cmd: "attach_evidence",
        payload: {
          tenderId,
          reqId: docId,
          contentHash,
          form: "whole_file",
          docDate: "2027-02-15",
          expiresOn: "2030-02-14",
        },
      },
      { cmd: "log_missing_item", payload: { tenderId, reqId: docId, brief: "Renewed certificate" } },
      { cmd: "request_missing_item", payload: { tenderId, itemId: docId } },
      { cmd: "waive_missing_item", payload: { tenderId, itemId: docId, reason: "A letter will do" } },
      { cmd: "move_requirement", payload: { tenderId, reqId: docId, toSectionId: sectionId } },
      { cmd: "set_milestone", payload: { tenderId, milestoneId: null, name: "Review", dueMs: 1_803_124_800_000 } },
      { cmd: "set_section_publishable", payload: { tenderId, sectionId, publishable: true } },
    ]) {
      expect(hook(message)).toEqual(message);
    }

    for (const bad of [
      { cmd: "decide_suggestion", payload: { tenderId, suggestionId: docId, accepted: "yes", reason: "" } },
      { cmd: "decide_suggestion", payload: { tenderId, suggestionId: docId, accepted: true } },
      { cmd: "draft_suggestion", payload: { tenderId, reqId: "7.1" } },
      { cmd: "draft_suggestion", payload: { tenderId, reqId: docId, prompt: "Say that we comply" } },
      { cmd: "take_back_suggestion", payload: { tenderId } },
      { cmd: "update_requirement_status", payload: { tenderId, reqId: docId, status: "invented" } },
      { cmd: "heritage_search", payload: { tenderId, query: "ok\u0000bad" } },
      { cmd: "withdraw_offer", payload: { tenderId } },
      ...[{ passageHash: "iso-45001.pdf" }, { contentHash: undefined }, { note: "x".repeat(201) }].map((wrong) => ({
        cmd: "offer_passage",
        payload: {
          tenderId,
          reqId: docId,
          contentHash: "b".repeat(64),
          passageHash: "c".repeat(64),
          note: null,
          ...wrong,
        },
      })),
      { cmd: "log_missing_item", payload: { tenderId, reqId: docId, brief: "   " } },
      { cmd: "waive_missing_item", payload: { tenderId, itemId: docId, reason: " " } },
      { cmd: "set_milestone", payload: { tenderId, milestoneId: null, name: "Review", dueMs: "tomorrow" } },
      {
        cmd: "attach_evidence",
        payload: {
          tenderId,
          reqId: docId,
          contentHash: "/etc/passwd",
          form: "whole_file",
          docDate: null,
          expiresOn: null,
        },
      },
      { cmd: "set_section_publishable", payload: { tenderId, sectionId, publishable: 1 } },
    ]) {
      expect(hook(bad).cmd).toBe("refused_by_isolation");
    }
  });

  it("passes the operations, security, intake, and governance commands and refuses malformed payloads", () => {
    for (const message of [
      { cmd: "operations_overview", payload: { tenderId } },
      {
        cmd: "confirm_or_change_deadline",
        payload: { tenderId, deadlineMs: 1_804_700_000_000, tz: "Africa/Lagos", submissionMethod: "Portal" },
      },
      { cmd: "interrogate_tender", payload: { tenderId, question: "ISO 45001" } },
      { cmd: "export_calendar_ics", payload: { tenderId } },
      { cmd: "export_audit_log", payload: {} },
      { cmd: "save_heritage_folder", payload: { allow: true } },
      { cmd: "remove_heritage_folder", payload: { scopeId: sectionId } },
      { cmd: "remove_heritage_folder", payload: { scopeId: "scope-0123456789abcdef" } },
      { cmd: "heritage_folders", payload: {} },
      { cmd: "run_heritage_index", payload: {} },
      {
        cmd: "record_outcome",
        payload: {
          tenderId,
          outcome: "won",
          debrief: "Strong score",
          baselineHours: 140,
          actualHours: 24,
          contractValueBand: "$50M-$100M",
          currency: "USD",
          lostBecause: null,
        },
      },
      { cmd: "toggle_critical_flag", payload: { tenderId, critical: true } },
      { cmd: "app_lock_action", payload: { action: "configure", passcode: "kotev-pilot-2026", timeoutMinutes: 15 } },
      { cmd: "choose_tender_files", payload: {} },
      { cmd: "ingest_tender_file", payload: { tenderId, fileNo: 2, amends: docId } },
      {
        cmd: "set_bid_rules",
        payload: { tenderId, rule: "others", leastBp: 8_000, components: ["Bid bond; caution"] },
      },
      { cmd: "rule_on_gate", payload: { tenderId, reqId: docId, isGate: false, reason: "The buyer waived it" } },
      {
        cmd: "rule_on_counting",
        payload: {
          tenderId,
          reqId: docId,
          counting: { importance: "critical", needs_document: true, applies: true },
          reason: "Clause 4 says so",
        },
      },
      {
        cmd: "raise_doubt",
        payload: { tenderId, reqId: docId, acceptedAt: null, kind: "wrong_words", note: "The page says 14 days" },
      },
      {
        cmd: "settle_doubt",
        payload: {
          tenderId,
          doubtId: docId,
          outcome: "corrected",
          quote: `The bid bond stays valid for 14 days. ${"The guarantor signs each page. ".repeat(20)}`,
          binding: "gate",
          reason: "Read on the page",
        },
      },
      {
        cmd: "override_requirement",
        payload: { tenderId, reqId: docId, status: "met", reason: "Verified signed original" },
      },
      {
        cmd: "allow_reuse",
        payload: { contentHash: "b".repeat(64), flags: ["confidential"], clients: ["Petro Nova"], isAllowed: true },
      },
      {
        cmd: "rate_heritage_match",
        payload: { tenderId, sectionId, contentHash: "b".repeat(64), useful: true, forgotten: true },
      },
      { cmd: "save_blind_pack", payload: { tenderId, evaluator: 2, agreedGapBp: 1_000, language: "fr" } },
      { cmd: "read_blind_sheet", payload: { tenderId } },
      {
        cmd: "import_eval_report",
        payload: {
          tenderId,
          payload: "{}",
          datasetKind: "synthetic",
          mode: "Qwen3-8B CPU",
          measuredOn: "2026-12-20",
          medianToksHundredths: 543,
          peakRssMib: 9070,
        },
      },
      { cmd: "export_analytics_bundle", payload: { tenderId, format: "json" } },
      { cmd: "mode_b_status", payload: {} },
      {
        cmd: "configure_mode_b",
        payload: {
          modeALock: false,
          providerName: "Verified Gateway",
          baseUrl: `https://llm.example.com/v1/${"a".repeat(220)}`,
          model: "Qwen3-32B",
          apiKey: `sk-${"k".repeat(240)}`,
          contractVerified: true,
        },
      },
      {
        cmd: "preview_online_draft",
        payload: {
          tenderId,
          reqId: docId,
          reason: "flawed_local",
          priorDraft: "Previous draft text",
          guidance: "Align with ISO 45001 ".repeat(18).trim(),
        },
      },
      {
        cmd: "generate_online_draft",
        payload: {
          tenderId,
          reqId: docId,
          reason: "insufficient_local",
          redactedExcerpt: "Clause 6.2.1",
          expectedExcerptHash: "c".repeat(64),
          redactions: 2,
          previewConfirmed: true,
          saveAsSuggestion: false,
        },
      },
      { cmd: "list_workpacks", payload: {} },
      { cmd: "sync_workpack", payload: {} },
      { cmd: "publish_section_version", payload: { tenderId, sectionId, contentBase64: "SGVsbG8gd29ybGQ=" } },
      { cmd: "download_section_version", payload: { tenderId, versionId: "d".repeat(64) } },
      {
        cmd: "create_workpack",
        payload: {
          title: "Pipeline Expansion",
          buyer: "Operator",
          referenceNo: "ITT-2027",
          jurisdiction: "Nigeria",
          owners: [{ department: "hse", keyId: docId }],
        },
      },
      { cmd: "section_owners", payload: { tenderId: null } },
      { cmd: "section_owners", payload: { tenderId } },
      { cmd: "set_section_owners", payload: { tenderId, owners: [{ department: "qa_qc", keyId: docId }] } },
      { cmd: "join_workpack", payload: { tenderId } },
      {
        cmd: "recover_keys",
        payload: {
          tenderId,
          oldDirectory: directory,
          oldCode: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
        },
      },
      {
        cmd: "next_recovery_kit",
        payload: { firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" },
      },
      {
        cmd: "change_recovery_kit",
        payload: { firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" },
      },
      { cmd: "rewrite_recovery_grants", payload: {} },
      {
        cmd: "take_over_proposal",
        payload: { tenderId, lost: docId, lostAt: 1_804_700_000_000, successor: docId },
      },
      {
        cmd: "take_over",
        payload: {
          tenderId,
          keepCode: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
          removed: [docId],
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
        },
      },
      { cmd: "rotate_key", payload: { tenderId, removed: [docId] } },
      {
        cmd: "hand_over",
        payload: { tenderId, newDirectory: directory, newCode: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S" },
      },
      { cmd: "my_in_app_alerts", payload: { tenderId } },
      {
        cmd: "request_early_shred",
        payload: { tenderId, firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" },
      },
      { cmd: "with_authority_visible", payload: {} },
      { cmd: "set_with_authority_visible", payload: { visible: false } },
      { cmd: "organisation_names", payload: {} },
      { cmd: "set_organisation_names", payload: { names: ["Kestrel Marine Ltd"], clients: ["Petro Nova"] } },
      { cmd: "draft_win_themes", payload: { tenderId } },
      { cmd: "layout_check", payload: { tenderId } },
      { cmd: "installed_library", payload: {} },
      { cmd: "install_library_file", payload: {} },
      { cmd: "check_library_update", payload: {} },
      { cmd: "search_mail_archive", payload: { query: "ISO 14001" } },
      { cmd: "submission_quality", payload: { tenderId } },
      { cmd: "winning_history", payload: { tenderId } },
      {
        cmd: "add_past_tender",
        payload: {
          corrects: tenderId,
          title: "River crossing",
          outcome: "lost",
          buyer: "Delta Gas Ltd",
          contractValueBand: null,
          lostBecause: "price",
          debrief: "Second on price",
        },
      },
      { cmd: "proven_set", payload: {} },
      { cmd: "save_proven_set_item", payload: { fileName: "yard-hse-plan.pdf", note: "Use the 2025 yard plan" } },
      { cmd: "hand_over_proven_set", payload: {} },
      { cmd: "proven_set_archive", payload: {} },
      {
        cmd: "reanchor",
        payload: { tenderId, firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" },
      },
      { cmd: "directory_view", payload: {} },
      {
        cmd: "add_directory_device",
        payload: {
          publicKeys: '{"device_id":"01900000-0000-7000-8000-00000000005a"}',
          keyId: docId,
          person: null,
          role: "department_lead",
          fingerprintCode,
        },
      },
      {
        cmd: "add_directory_device",
        payload: { publicKeys: "{}", keyId: null, person: "Amina HSE", role: "department_lead", fingerprintCode },
      },
      { cmd: "first_recovery_kit", payload: {} },
      {
        cmd: "start_organisation",
        payload: {
          person: "Ngozi Eze",
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
        },
      },
      { cmd: "work_pack_place", payload: {} },
      { cmd: "choose_work_pack_folder", payload: {} },
      { cmd: "mark_directory_inactive", payload: { deviceId: docId } },
      { cmd: "sign_directory", payload: {} },
      { cmd: "deliver_keys", payload: { tenderId } },
      { cmd: "confirm_repin", payload: { directory, fingerprintCode } },
      { cmd: "wipe_heritage_index", payload: {} },
      { cmd: "pinned_authority_code", payload: {} },
      { cmd: "key_ring_view", payload: {} },
      { cmd: "revoke_key", payload: { keyId: docId } },
      { cmd: "reassign_key", payload: { keyId: docId, successor: "Successor" } },
      { cmd: "rename_key", payload: { keyId: docId, person: "Amina HSE" } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: 0 } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: null } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: 0xffff_ffff } },
      { cmd: "install_licence_file", payload: {} },
      { cmd: "licence", payload: {} },
      { cmd: "diagnostic_log", payload: {} },
      { cmd: "check_for_update", payload: {} },
      { cmd: "install_update", payload: { version: "1.2.0" } },
      {
        cmd: "replace_authority_pc",
        payload: {
          oldDirectory: directory,
          oldCode: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
        },
      },
      { cmd: "sms_enabled", payload: {} },
      { cmd: "set_sms_enabled", payload: { enabled: true } },
      { cmd: "standby_pc", payload: {} },
      { cmd: "set_standby_pc", payload: { deviceId: docId } },
      { cmd: "notification_routes", payload: {} },
      {
        cmd: "save_notification_routes",
        payload: {
          routes: {
            smtpHost: "smtp.example.org",
            smtpPort: 587,
            smtpUser: "alerts",
            smtpPass: "secret-pass",
            smtpFrom: "alerts@example.org",
            ntfyUrl: "https://ntfy.example.org",
            ntfyToken: "token",
            smsUrl: "http://192.168.1.20:8080",
            smsUser: "sms",
            smsPass: "sms-pass",
            modemPort: "/dev/ttyUSB0",
            smsOrder: ["sms_android", "sms_modem", "sms_aggregator"],
          },
        },
      },
      { cmd: "test_notification_route", payload: { channel: "email" } },
      { cmd: "check_sms_health", payload: {} },
    ]) {
      expect(hook(message)).toEqual(message);
    }

    for (const bad of [
      ...[
        { acceptedAt: "now" },
        { kind: "boring" },
        { note: " " },
        { note: "a\nb" },
        { note: "x".repeat(201) },
        { acceptedAt: undefined },
      ].map((wrong) => ({
        cmd: "raise_doubt",
        payload: { tenderId, reqId: docId, acceptedAt: null, kind: "wrong_words", note: "14 days", ...wrong },
      })),
      ...[
        { outcome: "maybe" },
        { quote: "a\u0000b" },
        { quote: "x".repeat(4_001) },
        { binding: "maybe" },
        { reason: "" },
      ].map((wrong) => ({
        cmd: "settle_doubt",
        payload: {
          tenderId,
          doubtId: docId,
          outcome: "corrected",
          quote: "14 days",
          binding: "required",
          reason: "Page 3",
          ...wrong,
        },
      })),
      {
        cmd: "record_outcome",
        payload: {
          tenderId,
          outcome: "bribe",
          debrief: "",
          baselineHours: 1,
          actualHours: 1,
          contractValueBand: null,
          currency: null,
          lostBecause: null,
        },
      },
      ...[{ title: "" }, { outcome: "bribe" }, { lostBecause: "luck" }, { debrief: "a\u0000b" }, { corrects: "7" }].map(
        (wrong) => ({
          cmd: "add_past_tender",
          payload: {
            corrects: null,
            title: "River crossing",
            outcome: "lost",
            buyer: null,
            contractValueBand: null,
            lostBecause: "price",
            debrief: "",
            ...wrong,
          },
        }),
      ),
      { cmd: "app_lock_action", payload: { action: "bypass", passcode: null, timeoutMinutes: null } },
      { cmd: "save_heritage_folder", payload: { folderPath: "PastBids/2026", allow: true } },
      { cmd: "remove_heritage_folder", payload: { scopeId: "/home/lead/PastBids" } },
      { cmd: "interrogate_tender", payload: { tenderId, question: "bad\u0000query" } },
      { cmd: "export_audit_log", payload: { extra: 1 } },
      { cmd: "export_analytics_bundle", payload: { tenderId, format: "xml" } },
      { cmd: "allow_reuse", payload: { contentHash: "/etc/passwd", flags: [], clients: [], isAllowed: true } },
      { cmd: "allow_reuse", payload: { contentHash: "b".repeat(64), flags: "all", clients: [], isAllowed: true } },
      {
        cmd: "rate_heritage_match",
        payload: { tenderId, sectionId, contentHash: "/etc/passwd", useful: true, forgotten: false },
      },
      {
        cmd: "configure_mode_b",
        payload: {
          modeALock: false,
          providerName: "Verified Gateway",
          baseUrl: `https://llm.example.com/${"a".repeat(520)}`,
          model: "Qwen3-32B",
          apiKey: "secret-token",
          contractVerified: true,
        },
      },
      {
        cmd: "configure_mode_b",
        payload: {
          modeALock: false,
          providerName: "Verified Gateway",
          baseUrl: "https://llm.example.com/v1",
          model: "Qwen3-32B",
          apiKey: "secret token with space",
          contractVerified: true,
        },
      },
      {
        cmd: "preview_online_draft",
        payload: { tenderId, reqId: docId, reason: "invented", priorDraft: null, guidance: null },
      },
      {
        cmd: "preview_online_draft",
        payload: { tenderId, reqId: docId, reason: "flawed_local", priorDraft: null, guidance: "g".repeat(513) },
      },
      {
        cmd: "generate_online_draft",
        payload: {
          tenderId,
          reqId: docId,
          reason: "flawed_local",
          redactedExcerpt: "ok",
          expectedExcerptHash: "not-a-hash",
          redactions: 0,
          previewConfirmed: true,
          saveAsSuggestion: false,
        },
      },
      { cmd: "list_workpacks", payload: { extra: true } },
      { cmd: "sync_workpack", payload: { tenderId } },
      { cmd: "publish_section_version", payload: { tenderId, sectionId, contentBase64: "" } },
      { cmd: "section_owners", payload: { tenderId: "C:\\Bids" } },
      { cmd: "set_organisation_names", payload: { names: "Kestrel Marine Ltd", clients: [] } },
      { cmd: "set_organisation_names", payload: { names: ["Kestrel\u0000Marine"], clients: [] } },
      { cmd: "set_organisation_names", payload: { names: [], clients: ["Petro\u0000Nova"] } },
      {
        cmd: "set_organisation_names",
        payload: { names: Array.from({ length: 201 }, () => "Kestrel Marine"), clients: [] },
      },
      { cmd: "set_section_owners", payload: { tenderId, owners: [{ department: "sales", keyId: docId }] } },
      { cmd: "set_section_owners", payload: { tenderId, owners: [{ department: "hse", keyId: "/etc/passwd" }] } },
      { cmd: "set_section_owners", payload: { tenderId, owners: [{ department: "hse", keyId: docId, path: "/" }] } },
      { cmd: "set_section_owners", payload: { tenderId, owners: [null] } },
      {
        cmd: "set_section_owners",
        payload: { tenderId, owners: Array.from({ length: 6 }, () => ({ department: "hse", keyId: docId })) },
      },
      { cmd: "publish_section_version", payload: { tenderId, sectionId, contentBase64: "not-base64!" } },
      { cmd: "download_section_version", payload: { tenderId, versionId: "/etc/passwd" } },
      { cmd: "save_bid_pack", payload: { tenderId, path: "/home/lead/bid.zip" } },
      { cmd: "save_blind_pack", payload: { tenderId, evaluator: 3, agreedGapBp: 1_000, language: "fr" } },
      { cmd: "save_blind_pack", payload: { tenderId, evaluator: 1, agreedGapBp: 0, language: "fr" } },
      { cmd: "save_blind_pack", payload: { tenderId, evaluator: 1, agreedGapBp: 1_000, language: "de" } },
      { cmd: "read_blind_sheet", payload: { tenderId, path: "/home/lead/sheet.csv" } },
      {
        cmd: "create_workpack",
        payload: { title: "   ", buyer: null, referenceNo: null, jurisdiction: null, owners: [] },
      },
      { cmd: "join_workpack", payload: { tenderId: "short" } },
      {
        cmd: "recover_keys",
        payload: {
          tenderId,
          oldDirectory: directory,
          oldCode: "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S",
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
          path: "/home/lead/directory.json",
        },
      },
      {
        cmd: "next_recovery_kit",
        payload: {
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
          path: "/tmp",
        },
      },
      {
        cmd: "change_recovery_kit",
        payload: {
          firstShare: "AAAAA-BBBBB-CCCCC-DDDDD",
          secondShare: "EEEEE-FFFFF-GGGGG-HHHHH",
          path: "/tmp",
        },
      },
      { cmd: "rewrite_recovery_grants", payload: { path: "/tmp" } },
      { cmd: "rotate_key", payload: { tenderId, removed: ["/etc/passwd"] } },
      {
        cmd: "request_early_shred",
        payload: { tenderId, firstShare: "short", secondShare: "also-short", path: "/tmp" },
      },
      {
        cmd: "add_directory_device",
        payload: {
          publicKeys: '{"device_id":"x"}',
          keyId: docId,
          person: null,
          role: "department_lead",
          fingerprintCode,
          path: "/home/lead/keys.json",
        },
      },
      {
        cmd: "add_directory_device",
        payload: { publicKeys: "{}", keyId: "a name", person: null, role: "department_lead", fingerprintCode },
      },
      { cmd: "first_recovery_kit", payload: { path: "/tmp/kit.txt" } },
      {
        cmd: "start_organisation",
        payload: { person: "", firstShare: "AAAAA-BBBBB-CCCCC-DDDDD", secondShare: "EEEEE-FFFFF-GGGGG-HHHHH" },
      },
      { cmd: "start_organisation", payload: { person: "Ngozi Eze", firstShare: "short", secondShare: "short" } },
      { cmd: "work_pack_place", payload: { path: "/srv/bids" } },
      { cmd: "choose_work_pack_folder", payload: { path: "/srv/bids" } },
      { cmd: "confirm_repin", payload: { directory, fingerprintCode, path: "/home/lead/directory.json" } },
      { cmd: "heritage_folders", payload: { path: "/home/lead" } },
      { cmd: "wipe_heritage_index", payload: { path: "/home/lead/index" } },
      { cmd: "revoke_key", payload: { keyId: docId, path: "/home/lead/key" } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: 0, path: "/home/lead/kotev.db" } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: 0x1_0000_0000 } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY", told: -1 } },
      { cmd: "destroy_local_data", payload: { confirm: "DESTROY" } },
      { cmd: "install_licence_file", payload: { path: "/home/lead/licence.json" } },
      { cmd: "licence", payload: { path: "/home/lead/licence.json" } },
      { cmd: "diagnostic_log", payload: { path: "/home/lead/diagnostics.log" } },
      { cmd: "check_for_update", payload: { endpoint: "https://updates.example" } },
      { cmd: "install_update", payload: {} },
      { cmd: "install_update", payload: { version: "" } },
      { cmd: "install_update", payload: { version: "1.2.0", url: "https://updates.example" } },
      { cmd: "check_sms_health", payload: { path: "/tmp/x" } },
      {
        cmd: "save_notification_routes",
        payload: {
          routes: {
            smtpHost: "smtp.example.org",
            smtpPort: 587,
            smtpUser: "alerts",
            smtpPass: "secret-pass",
            smtpFrom: "alerts@example.org",
            ntfyUrl: "https://ntfy.example.org",
            ntfyToken: "token",
            smsUrl: "http://192.168.1.20:8080",
            smsUser: "sms",
            smsPass: "sms-pass",
            modemPort: "/dev/ttyUSB0",
            smsOrder: ["sms_modem", "sms_modem", "sms_aggregator"],
          },
        },
      },
      {
        cmd: "save_notification_routes",
        payload: {
          routes: {
            smtpHost: "smtp.example.org",
            smtpPort: 587,
            smtpUser: "alerts",
            smtpPass: "secret-pass",
            smtpFrom: "alerts@example.org",
            ntfyUrl: "https://ntfy.example.org",
            ntfyToken: "token",
            smsUrl: "http://192.168.1.20:8080",
            smsUser: "sms",
            smsPass: "sms-pass",
            modemPort: "/dev/ttyUSB0",
            smsOrder: ["sms_android", "sms_modem", "sms_aggregator"],
          },
          path: "/home/lead/routes.json",
        },
      },
      { cmd: "unknown_unregistered_command", payload: {} },
    ]) {
      expect(hook(bad).cmd).toBe("refused_by_isolation");
    }
    expect(hook({ cmd: "plugin:updater|check", payload: {} }).cmd).toBe("plugin:updater|check");
  });
});
