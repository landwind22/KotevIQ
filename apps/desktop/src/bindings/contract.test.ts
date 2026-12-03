import { describe, expect, it } from "vitest";
import type { z } from "zod";
import { type Api, ContractError, createApi } from "./api";
import { ids, leadWorld, type MemoryWorld, memoryCore, sampleWorld } from "./memory";
import { AuthorityDesk, SectionWorkspace, Session, SyncStatus, TenderId } from "./schema";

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
    expect(desk.readiness).toMatchObject({ blocked: true, score: { basis_points: 6470, band: "intermediate" } });
    await expect(api.mySection({ tenderId })).resolves.toMatchObject({ section: { department: "hse" } });
  });

  it("fr_40_refuses_a_band_that_disagrees_with_its_score", async () => {
    const world = sampleWorld();
    const qaqc = world.desk.readiness.sections[0];
    if (!qaqc) throw new Error("fixture changed");
    qaqc.basis_points = 9_899;
    qaqc.band = "go";
    const error = await refusal(apiFor(world).authorityDesk({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["section band disagrees with its score"]);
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
    const workspace = world.sections[ids.key.hse];
    if (!workspace) throw new Error("fixture changed");
    workspace.readiness.section_id = ids.section.legal;
    const error = await refusal(apiFor(world).mySection({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["readiness is for another section"]);
  });

  it("fr_41_refuses_a_workspace_whose_gate_count_disagrees_with_its_lines", async () => {
    const world = leadWorld();
    const workspace = world.sections[ids.key.hse];
    if (!workspace) throw new Error("fixture changed");
    workspace.readiness.gate_open = 0;
    const error = await refusal(apiFor(world).mySection({ tenderId }));
    expect(error.issues.map((i) => i.message)).toEqual(["open gates disagree with lines"]);
  });

  it("c_19_refuses_a_field_it_does_not_know_such_as_a_path", async () => {
    const world = leadWorld();
    const section = world.sections[ids.key.hse];
    if (!section?.requirements[0]) throw new Error("fixture changed");
    Object.assign(section.requirements[0], { file_path: "C:\\Users\\lead\\Bids\\iso45001.pdf" });
    const error = await refusal(apiFor(world).mySection({ tenderId }));
    expect(error.issues[0]).toMatchObject({ code: "unrecognized_keys", keys: ["file_path"] });
  });

  it("c_19_refuses_a_display_name_that_is_a_path", async () => {
    const world = leadWorld();
    const section = world.sections[ids.key.hse];
    if (!section?.documents[0]) throw new Error("fixture changed");
    section.documents[0].file_name = "C:\\Users\\lead\\Bids\\ITT.pdf";
    const error = await refusal(apiFor(world).mySection({ tenderId }));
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
    [AuthorityDesk, SectionWorkspace, Session, SyncStatus].forEach(walk);
    expect(keys.has("file_name")).toBe(true);
    expect([...keys].filter((k) => /path|dir|folder|location|url/i.test(k))).toEqual([]);
  });
});
