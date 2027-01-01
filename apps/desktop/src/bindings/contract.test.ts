import { describe, expect, it } from "vitest";
import type { z } from "zod";
import { type Api, ContractError, CoreRefusal, createApi } from "./api";
import { ids, leadWorld, type MemoryWorld, memoryCore, sampleWorld, unenrolledWorld } from "./memory";
import { buildScenarioWorld } from "./sample-scenarios";
import {
  AlertsDelivery,
  AppLockStatus,
  AuthorityDesk,
  AuthorityStatus,
  BidPackSaved,
  BlindSheet,
  DiskEncryptionStatus,
  DocId,
  FinalPolish,
  HeritageScope,
  HeritageSearch,
  IndexSummary,
  IngestResult,
  InstalledLibrary,
  InterrogationAnswer,
  LayoutCheck,
  MailHit,
  ModeBStatus,
  OnlineDraftPreview,
  OnlineDraftResult,
  OperationsOverview,
  PilotMetrics,
  ProvenSet,
  QualityLearning,
  ReadinessDetail,
  SectionDraft,
  SectionWorkspace,
  Session,
  SourcePage,
  SuggestionId,
  SyncStatus,
  TenderId,
  ThisPc,
  VersionId,
  WinDraft,
  WinningHistory,
  WorkpackSummary,
  WorkpackSyncResult,
  WorkpacksOverview,
} from "./schema";

const tenderId = TenderId.parse(ids.tender);
const apiFor = (world: MemoryWorld): Api => createApi(memoryCore(world).transport);

async function refusal(promise: Promise<unknown>): Promise<ContractError> {
  const error = await promise.then(
    () => null,
    (e: unknown) => e,
  );
  if (!(error instanceof ContractError)) throw new Error(`expected a ContractError, got ${String(error)}`);
  return error;
}

describe("the bindings contract", () => {
  it("accepts every reply of the sample core", async () => {
    const api = apiFor(leadWorld());
    await expect(api.session()).resolves.toMatchObject({ role: "department_lead" });
    await expect(api.syncStatus()).resolves.toMatchObject({ online: true });
    const desk = await apiFor(sampleWorld()).authorityDesk({ tenderId });
    expect(desk.readiness).toMatchObject({ blocked: true, score: { basis_points: 7058, band: "intermediate" } });
    await expect(api.mySection({ tenderId, sectionId: null })).resolves.toMatchObject({
      section: { department: "hse" },
    });
  });

  it("fr_40_refuses_a_band_that_disagrees_with_its_score", async () => {
    const world = sampleWorld();
    const qaqc = world.desk.readiness.sections[0];
    if (!qaqc) throw new Error("fixture changed");
    qaqc.others_basis_points = 7_999;
    qaqc.band = "go";
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["section band disagrees with its score"]);
  });

  it("fr_95_refuses_a_bid_that_is_ready_with_an_open_gate", async () => {
    const world = sampleWorld();
    world.desk.readiness.ready = true;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual([
      "ready disagrees with the gates, the doubts, the critical requirements and the band",
    ]);
  });

  it("fr_95_refuses_a_bid_that_is_called_good_with_an_open_gate", async () => {
    const world = sampleWorld();
    world.desk.readiness.good = true;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["good disagrees with what holds the bid and the score"]);
  });

  it("fr_107_refuses_a_bid_that_is_ready_with_an_open_flag_on_the_work_of_the_ai", async () => {
    const { world } = buildScenarioWorld("ready_go", "authority");
    world.desk.readiness.open_doubts = 1;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual([
      "ready disagrees with the gates, the doubts, the critical requirements and the band",
    ]);
  });

  it("fr_40_refuses_a_band_without_a_score", async () => {
    const world = sampleWorld();
    world.desk.readiness.basis_points = null;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["overall band disagrees with its score"]);
  });

  it("fr_41_refuses_an_unblocked_tender_with_an_open_gate", async () => {
    const world = sampleWorld();
    world.desk.readiness.blocked = false;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["blocked disagrees with open gates"]);
  });

  it("fr_41_refuses_a_gate_count_that_disagrees_with_the_lines", async () => {
    const world = sampleWorld();
    const hse = world.desk.readiness.sections[1];
    if (!hse) throw new Error("fixture changed");
    hse.gate_open = 0;
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["open gates disagree with lines"]);
  });

  it("c_11_refuses_a_workspace_scored_for_another_section", async () => {
    const world = leadWorld();
    const workspace = world.sections[ids.section.hse];
    if (!workspace) throw new Error("fixture changed");
    workspace.readiness.section_id = ids.section.legal;
    const error = await refusal(apiFor(world).mySection({ tenderId, sectionId: null }));
    expect(error.issues.map((i) => i.message)).toEqual(["readiness is for another section"]);
  });

  it("fr_41_refuses_a_workspace_whose_gate_count_disagrees_with_its_lines", async () => {
    const world = leadWorld();
    const workspace = world.sections[ids.section.hse];
    if (!workspace) throw new Error("fixture changed");
    workspace.readiness.gate_open = 0;
    const error = await refusal(apiFor(world).mySection({ tenderId, sectionId: null }));
    expect(error.issues.map((i) => i.message)).toEqual(["open gates disagree with lines"]);
  });

  it("c_19_refuses_a_field_it_does_not_know_such_as_a_path", async () => {
    const world = leadWorld();
    const section = world.sections[ids.section.hse];
    if (!section?.requirements[0]) throw new Error("fixture changed");
    Object.assign(section.requirements[0], { file_path: "C:\\Users\\lead\\Bids\\iso45001.pdf" });
    const error = await refusal(apiFor(world).mySection({ tenderId, sectionId: null }));
    expect(error.issues[0]).toMatchObject({ code: "unrecognized_keys", keys: ["file_path"] });
  });

  it("c_19_refuses_a_display_name_that_is_a_path", async () => {
    const world = leadWorld();
    const section = world.sections[ids.section.hse];
    if (!section?.documents[0]) throw new Error("fixture changed");
    section.documents[0].file_name = "C:\\Users\\lead\\Bids\\ITT.pdf";
    const error = await refusal(apiFor(world).mySection({ tenderId, sectionId: null }));
    expect(error.issues.map((i) => i.message)).toEqual(["a display name is never a path"]);
  });

  it("refuses a fixed offset where a named time zone belongs", async () => {
    const world = sampleWorld();
    world.session.time_zone = "+01:00";
    const error = await refusal(apiFor(world).session());
    expect(error.issues.map((i) => i.message)).toEqual(["not a named IANA time zone"]);
  });

  it("no_type_in_the_bindings_has_a_path_field", () => {
    const keys = new Set<string>();
    const seen = new Set<unknown>();
    const isSchema = (x: unknown): x is z.core.$ZodType => typeof x === "object" && x !== null && "_zod" in x;
    const walk = (schema: z.core.$ZodType): void => {
      if (seen.has(schema)) return;
      seen.add(schema);
      const def: Record<string, unknown> = { ...schema._zod.def };
      const shape = def.type === "object" ? Object.entries(def.shape as Record<string, unknown>) : [];
      for (const [key] of shape) keys.add(key);
      const options = Array.isArray(def.options) ? def.options : [];
      const nested = [def.element, def.innerType, def.in, def.out, ...options, ...shape.map(([, child]) => child)];
      nested.filter(isSchema).forEach(walk);
    };
    [
      AuthorityDesk,
      SectionWorkspace,
      Session,
      SyncStatus,
      ThisPc,
      SourcePage,
      ReadinessDetail,
      FinalPolish,
      AlertsDelivery,
      PilotMetrics,
      HeritageSearch,
      OperationsOverview,
      HeritageScope,
      InterrogationAnswer,
      IngestResult,
      IndexSummary,
      AppLockStatus,
      DiskEncryptionStatus,
      ModeBStatus,
      OnlineDraftPreview,
      OnlineDraftResult,
      WorkpackSummary,
      WorkpacksOverview,
      WorkpackSyncResult,
      SectionDraft,
      AuthorityStatus,
      WinDraft,
      LayoutCheck,
      BidPackSaved,
      BlindSheet,
      InstalledLibrary,
      MailHit,
      QualityLearning,
      WinningHistory,
      ProvenSet,
    ].forEach(walk);
    expect(keys.has("file_name")).toBe(true);
    // `base_url` on ModeBStatus is the verified external HTTPS provider endpoint (FR-102), never a local file path.
    expect([...keys].filter((k) => /path|dir|folder|location|url/i.test(k))).toEqual(["base_url"]);
  });

  it("c_09_refuses_an_accepted_suggestion_without_sources_or_passing_checks", async () => {
    const world = sampleWorld();
    const blocked = world.finalPolish.suggestions.find((s) => s.suggestion_id === ids.suggestion.ltiNoSource);
    if (!blocked) throw new Error("fixture changed");
    blocked.state = "accepted";
    const error = await refusal(apiFor(world).finalPolish({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["accepted suggestion violates C-09"]);
  });

  it("c_10_refuses_final_polish_decisions_from_a_department_lead", async () => {
    const api = apiFor(leadWorld());
    await expect(
      api.decideSuggestion({
        tenderId,
        suggestionId: SuggestionId.parse(ids.suggestion.routeSurvey),
        accepted: true,
        reason: "The draft names no certificate",
      }),
    ).rejects.toMatchObject({ code: "not_allowed" });
    await expect(api.releaseBid({ tenderId })).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("c_11_refuses_open_source_for_another_departments_page_from_a_department_lead", async () => {
    const api = apiFor(leadWorld());
    // Page 21 belongs to HSE (allowed); page 14 belongs to QA/QC (refused).
    const hsePage = await api.openSource({ docId: DocId.parse(ids.doc.itt), page: 21 });
    expect(hsePage.clauses.every((c) => c.req_id === ids.req.iso45001)).toBe(true);
    await expect(api.openSource({ docId: DocId.parse(ids.doc.itt), page: 14 })).rejects.toMatchObject({
      code: "not_allowed",
    });
    await expect(
      api.renderSourceCrop({
        docId: DocId.parse(ids.doc.itt),
        page: 21,
        bbox: [0, 0, 5_000, 5_000],
        maxWidth: 640,
      }),
    ).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("enforces_decision_finality_on_already_decided_suggestions", async () => {
    const api = apiFor(sampleWorld());
    const alreadyAccepted = SuggestionId.parse(ids.suggestion.wpsAccepted);
    await expect(
      api.decideSuggestion({ tenderId, suggestionId: alreadyAccepted, accepted: false, reason: "" }),
    ).rejects.toMatchObject({ code: "refused" });
  });

  it("enforces_fr_86_and_c_11_on_workpack_draft_publish_download_and_creation", async () => {
    const leadApi = apiFor(leadWorld());
    const sampleB64 = btoa("HSE section draft content");
    const sectionId = (await leadApi.mySection({ tenderId, sectionId: null })).section.section_id;
    // HSE starts private (drafting): publishing a draft is refused until FR-86 switch is on.
    await expect(
      leadApi.publishSectionVersion({ tenderId, sectionId, contentBase64: sampleB64 }),
    ).rejects.toMatchObject({
      code: "not_allowed",
    });
    await leadApi.setSectionPublishable({ tenderId, sectionId, publishable: true });
    const published = await leadApi.publishSectionVersion({ tenderId, sectionId, contentBase64: sampleB64 });
    const latest = published.section.versions.at(-1);
    if (!latest) throw new Error("expected published section version");
    expect(latest.seq).toBe(1);
    const ownDraft = await leadApi.downloadSectionVersion({ tenderId, versionId: latest.version_id });
    expect(ownDraft.content_base64).toBe(sampleB64);

    // Lead cannot download another department's version (QA/QC v1) or create a Work Pack.
    const qaqcVersionId = VersionId.parse("71".repeat(32));
    await expect(leadApi.downloadSectionVersion({ tenderId, versionId: qaqcVersionId })).rejects.toMatchObject({
      code: "not_allowed",
    });
    await expect(
      leadApi.createWorkpack({ title: "Blocked", buyer: null, referenceNo: null, jurisdiction: null, owners: [] }),
    ).rejects.toMatchObject({ code: "not_allowed" });

    // Authority can list, sync, create, join, and download any published department draft.
    const authApi = apiFor(sampleWorld());
    const overview = await authApi.listWorkpacks();
    expect(overview.workpacks).toHaveLength(1);
    const synced = await authApi.syncWorkpack();
    expect(synced.offline).toBe(false);
    const qaqcDraft = await authApi.downloadSectionVersion({ tenderId, versionId: qaqcVersionId });
    expect(qaqcDraft.department).toBe("qa_qc");
    const created = await authApi.createWorkpack({
      title: "New LNG Terminal",
      buyer: "Delta Gas",
      referenceNo: "ITT-99",
      jurisdiction: "Nigeria",
      owners: [],
    });
    expect(created.key_epoch).toBe(1);
    const joined = await authApi.joinWorkpack({ tenderId: created.tender_id });
    expect(joined.tender_id).toBe(created.tender_id);
  });
});

describe("the core's refusals", () => {
  const failing = (error: unknown): Api => createApi(() => Promise.reject(error));

  it("adr_0039_a_refusal_with_a_known_code_reaches_the_interface_as_that_code", async () => {
    const error = await apiFor(unenrolledWorld())
      .session()
      .then(
        () => null,
        (e: unknown) => e,
      );
    expect(error).toBeInstanceOf(CoreRefusal);
    expect(error).toMatchObject({ command: "session", code: "not_enrolled" });
  });

  it("adr_0039_anything_else_that_fails_is_passed_on_as_it_came", async () => {
    for (const error of [{ code: "no_such_code", message: "?" }, "command this_pc not allowed", new Error("ipc")]) {
      await expect(failing(error).thisPc()).rejects.toBe(error);
    }
  });

  it("adr_0039_refuses_public_keys_that_are_not_a_pcs_and_a_code_of_another_shape", async () => {
    const keys = { device_id: ids.org, ed25519_public: `${"A".repeat(43)}=`, x25519_public: `${"A".repeat(43)}=` };
    const reply = (public_keys: string, fingerprint_code = "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S") =>
      ThisPc.safeParse({ public_keys, fingerprint_code }).success;
    expect(reply(JSON.stringify(keys))).toBe(true);
    expect(reply(JSON.stringify({ ...keys, path: "C:\\keys.json" }))).toBe(false);
    expect(reply(JSON.stringify({ ...keys, ed25519_public: "short=" }))).toBe(false);
    expect(reply("not json")).toBe(false);
    expect(reply(JSON.stringify(keys), "4F7KQ2M9XDR8TWB6HJNP3CVZA0YE5G1S")).toBe(false);
    expect(reply(JSON.stringify(keys), "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1U")).toBe(false);
  });
});
