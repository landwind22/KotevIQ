// What the sample core traces: every change by hand, with what the lead of the section had published by then.
import type { z } from "zod";
import { isAsked } from "./gates";
import type { AuthorityDesk, ChangeTrace, FinalPolish, SectionWorkspace, Session } from "./schema";

type WireTrace = z.input<typeof ChangeTrace>;
export type WireChange = WireTrace["changes"][number];
type WireReply = z.input<typeof FinalPolish>;
/** The world keeps no lead's input with a suggestion: `polishReply` reads it from the drafts. */
type WireSuggestion = Omit<WireReply["suggestions"][number], "lead">;
export type WireFinalPolish = Omit<WireReply, "suggestions"> & { suggestions: WireSuggestion[] };
type WireInsertion = NonNullable<z.input<typeof SectionWorkspace>["release"]>["left_out"][number];
type WireRequirement = z.input<typeof AuthorityDesk>["requirements"][number];

/** What the lead said about a requirement, with the latest draft at that moment. */
export interface LeadClaim {
  req_id: string;
  version_id: string;
  status: WireRequirement["status"];
}

/** What of the sample world the trace reads and writes. */
interface TracedWorld {
  session: Pick<z.input<typeof Session>, "person" | "role">;
  desk: Pick<z.input<typeof AuthorityDesk>, "requirements" | "sections" | "key_holders">;
  finalPolish: WireFinalPolish;
  drafts?: Record<string, { content_base64: string }>;
  /** Every change by hand, the newest first. */
  trace: WireChange[];
  /** What the leads claimed, the oldest first. A status that the Authority set is none. */
  claims: LeadClaim[];
}

const SET_BY_HAND_AT = Date.parse("2027-02-25T16:10:00Z");

const decode = (base64: string) => new TextDecoder().decode(Uint8Array.from(atob(base64), (c) => c.charCodeAt(0)));

/** The paragraph of the draft that names the clause. The real core also finds one that shares its words. */
function passageOf(draft: string | undefined, clause: string | null): WireChange["lead"]["drafts"][number]["passage"] {
  if (draft === undefined) return { kind: "not_on_this_pc" };
  if (/^(%PDF|PK)/.test(draft)) return { kind: "file" };
  const text = draft.split("\n").find((line) => clause !== null && line.includes(clause));
  return text ? { kind: "closest", text: text.trim() } : { kind: "none_close" };
}

function leadInputOf(world: TracedWorld, reqId: string): WireChange["lead"] {
  const requirement = world.desk.requirements.find((req) => req.req_id === reqId);
  const section = world.desk.sections.find((sec) => sec.section_id === requirement?.section_id);
  const nameOf = (key?: string) => world.desk.key_holders.find((holder) => holder.key_id === key)?.person ?? "Lead";
  const versions = section?.versions ?? [];
  const claimedWith = (seq: number) => {
    const known = new Set(versions.filter((version) => version.seq <= seq).map((version) => version.version_id));
    return world.claims.findLast((claim) => claim.req_id === reqId && known.has(claim.version_id))?.status ?? null;
  };
  return {
    owner: nameOf(section?.owner_key_id),
    drafts: versions
      .map((version) => {
        const stored = world.drafts?.[version.version_id];
        return {
          seq: version.seq,
          by_person: nameOf(version.author_key_id),
          published_at: version.created_at,
          status: claimedWith(version.seq),
          passage: passageOf(stored && decode(stored.content_base64), requirement?.clause_ref ?? null),
        };
      })
      .reverse(),
  };
}

/** Writes down what the lead says about a requirement now. It says nothing before the first draft. */
export function recordClaim(world: TracedWorld, req: Pick<WireRequirement, "req_id" | "section_id" | "status">) {
  const version = world.desk.sections.find((sec) => sec.section_id === req.section_id)?.versions.at(-1);
  if (version) world.claims.push({ req_id: req.req_id, version_id: version.version_id, status: req.status });
}

/** Whether the bid still has to answer the clause. A text for any other one has no place in the bid. */
export const clauseStands = (world: TracedWorld, reqId: string) =>
  world.desk.requirements.some((req) => req.req_id === reqId && isAsked(req));

/** Final Polish as the core sends it: each suggestion stands beside what its lead wrote. */
export const polishReply = (world: TracedWorld): WireReply => ({
  ...world.finalPolish,
  suggestions: world.finalPolish.suggestions.map((item) => ({
    ...item,
    state: clauseStands(world, item.req_id) ? item.state : "clause_replaced",
    lead: leadInputOf(world, item.req_id),
  })),
});

export function recordChange(
  world: TracedWorld,
  made: { reqId: string; what: WireChange["what"]; reason: string | null; at: number; person?: string },
) {
  const requirement = world.desk.requirements.find((req) => req.req_id === made.reqId);
  const section = world.desk.sections.find((sec) => sec.section_id === requirement?.section_id);
  if (!requirement || !section) return;
  world.trace.unshift({
    req_id: requirement.req_id,
    clause_ref: requirement.clause_ref,
    page: requirement.page,
    quote: requirement.quote,
    department: section.department,
    what: made.what,
    by_person: made.person ?? world.session.person,
    at: made.at,
    reason: made.reason,
    lead: leadInputOf(world, made.reqId),
  });
}

export function decidedText(
  item: WireSuggestion,
  decision: "accepted" | "rejected" | "taken_back",
): WireChange["what"] {
  const sources = item.sources.map(({ title, page, doc_date, passage, offered_by }) => ({
    title,
    page,
    doc_date,
    passage,
    offered_by,
  }));
  return { kind: "text_decided", decision, text: item.text, origin: item.origin, sources, released_in: null };
}

const authorityOf = (world: TracedWorld) =>
  world.desk.key_holders.find((holder) => holder.role === "authority")?.person ?? "Authority";

/** Traces what the sample world holds from its start: the claims, the status set by hand, and the decisions on its suggestions. */
export function traceSample(world: TracedWorld) {
  world.trace = [];
  world.claims = [];
  const person = authorityOf(world);
  for (const req of world.desk.requirements) {
    if (req.override_reason === null && req.status !== "extracted" && req.status !== "assigned")
      recordClaim(world, req);
  }
  for (const req of world.desk.requirements) {
    if (req.override_reason === null) continue;
    const what = { kind: "status_set" as const, from: "assigned" as const, to: req.status };
    recordChange(world, { reqId: req.req_id, what, reason: req.override_reason, at: SET_BY_HAND_AT, person });
  }
  const decided = world.finalPolish.suggestions.flatMap((item) => (item.decided ? [{ item, ...item.decided }] : []));
  for (const { item, accepted, reason, at } of decided.sort((a, b) => a.at - b.at)) {
    const what = decidedText(item, accepted ? "accepted" : "rejected");
    recordChange(world, { reqId: item.req_id, what, reason, at, person });
  }
}

/** The latest acceptance of this text, as the trace keeps it. */
const acceptanceOf = (world: TracedWorld, item: WireSuggestion) =>
  world.trace.find(
    ({ req_id, what }) =>
      req_id === item.req_id && what.kind === "text_decided" && what.decision === "accepted" && what.text === item.text,
  );

/** The accepted texts that the bid holds. */
export const inTheBid = (world: TracedWorld) =>
  world.finalPolish.suggestions.filter(
    (item) => (item.state === "accepted" || item.state === "released") && clauseStands(world, item.req_id),
  );

/** The texts that a release puts in one section of the sample bid, with the draft that stood there at each decision. */
export function insertionsOf(world: TracedWorld, department: string): WireInsertion[] {
  return inTheBid(world)
    .filter((item) => item.department === department)
    .map((item) => {
      const latest = (acceptanceOf(world, item)?.lead ?? leadInputOf(world, item.req_id)).drafts[0];
      return {
        clause_ref: item.clause_ref,
        quote: item.original_excerpt,
        text: item.text,
        origin: item.origin,
        reason: item.decided?.reason ?? null,
        decided_with: latest ? { kind: "draft", seq: latest.seq } : { kind: "no_draft" },
      };
    });
}

/** Writes into the trace which decisions a release holds, and which texts of the one before it are gone. */
export function traceRelease(world: TracedWorld, at: number) {
  const { round } = world.finalPolish;
  const before = world.trace.filter(
    ({ what }) => what.kind === "text_decided" && what.decision === "accepted" && what.released_in === round - 1,
  );
  const held = new Set(inTheBid(world).map((item) => acceptanceOf(world, item)));
  for (const change of held) if (change?.what.kind === "text_decided") change.what.released_in = round;
  const texts = new Set(inTheBid(world).map((item) => `${item.req_id}:${item.text}`));
  for (const change of before) {
    const { what } = change;
    if (what.kind !== "text_decided" || texts.has(`${change.req_id}:${what.text}`)) continue;
    const left = { ...what, decision: "left_out" as const, sources: null, released_in: round };
    world.trace.unshift({ ...change, what: left, by_person: authorityOf(world), at, reason: null });
  }
}

/** Takes the names and passages of the wiped index out of the trace too. */
export function wipeTracedSources(world: TracedWorld) {
  for (const { what } of world.trace) {
    if (what.kind !== "text_decided") continue;
    const title = (of: string | null) => (what.origin === "external" ? of : null);
    // What a Bid Manager offered comes from no file on this PC.
    const left = what.sources?.map((source) =>
      source.offered_by === null ? { ...source, title: title(source.title), passage: null } : source,
    );
    what.sources = left ?? null;
  }
}

/** The trace as this PC sees it: the sources and the undecided texts stay with the Authority (C-19). */
export function traceReply(world: TracedWorld): WireTrace {
  const isAuthority = world.session.role === "authority";
  const changes = world.trace.flatMap((change): WireChange[] => {
    const { what } = change;
    if (what.kind !== "text_decided") return [change];
    // The PC that took a text back says so itself. The others learn it from the next release.
    if (isAuthority) return what.decision === "left_out" && what.sources === null ? [] : [change];
    if (what.released_in === null) return [];
    return [{ ...change, what: { ...what, sources: null } }];
  });
  return { tender_title: world.finalPolish.tender_title, changes };
}
