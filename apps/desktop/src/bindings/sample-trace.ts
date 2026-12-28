// What the sample core traces: every change by hand, with what the lead of the section had published by then.
import type { z } from "zod";
import type { AuthorityDesk, ChangeTrace, FinalPolish, SectionWorkspace, Session } from "./schema";

type WireTrace = z.input<typeof ChangeTrace>;
export type WireChange = WireTrace["changes"][number];
type WireReply = z.input<typeof FinalPolish>;
/** The world keeps no lead's input with a suggestion: `polishReply` reads it from the drafts. */
type WireSuggestion = Omit<WireReply["suggestions"][number], "lead">;
export type WireFinalPolish = Omit<WireReply, "suggestions"> & { suggestions: WireSuggestion[] };
type WireInsertion = NonNullable<z.input<typeof SectionWorkspace>["release"]>["insertions"][number];

/** What of the sample world the trace reads and writes. */
interface TracedWorld {
  session: Pick<z.input<typeof Session>, "person" | "role">;
  desk: Pick<z.input<typeof AuthorityDesk>, "requirements" | "sections" | "key_holders">;
  finalPolish: WireFinalPolish;
  drafts?: Record<string, { content_base64: string }>;
  /** Every change by hand, the newest first. */
  trace: WireChange[];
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
  const byHand = requirement?.override_reason !== null;
  return {
    owner: nameOf(section?.owner_key_id),
    drafts: (section?.versions ?? [])
      .map((version) => {
        const stored = world.drafts?.[version.version_id];
        return {
          seq: version.seq,
          by_person: nameOf(version.author_key_id),
          published_at: version.created_at,
          status: byHand ? null : (requirement?.status ?? null),
          passage: passageOf(stored && decode(stored.content_base64), requirement?.clause_ref ?? null),
        };
      })
      .reverse(),
  };
}

/** Final Polish as the core sends it: each suggestion stands beside what its lead wrote. */
export const polishReply = (world: TracedWorld): WireReply => ({
  ...world.finalPolish,
  suggestions: world.finalPolish.suggestions.map((item) => ({ ...item, lead: leadInputOf(world, item.req_id) })),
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
  const sources = item.sources.map(({ title, page, doc_date, passage }) => ({ title, page, doc_date, passage }));
  return { kind: "text_decided", decision, text: item.text, origin: item.origin, sources, released_in: null };
}

/** Traces what the sample world holds from its start: the status set by hand, and the decisions on its suggestions. */
export function traceSample(world: TracedWorld) {
  world.trace = [];
  const person = world.desk.key_holders.find((holder) => holder.role === "authority")?.person ?? "Authority";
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

/** The texts that a release puts in the sections of the sample bid. */
export function insertionsOf(world: TracedWorld, department: string): WireInsertion[] {
  return world.finalPolish.suggestions
    .filter((item) => item.department === department && (item.state === "accepted" || item.state === "released"))
    .map((item) => {
      const latest = leadInputOf(world, item.req_id).drafts[0];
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

/** The trace as this PC sees it: the sources and the undecided texts stay with the Authority (C-19). */
export function traceReply(world: TracedWorld): WireTrace {
  const { round, suggestions } = world.finalPolish;
  const released = new Set(suggestions.filter((item) => item.state === "released").map((item) => item.text));
  const isAuthority = world.session.role === "authority";
  const changes = world.trace.flatMap((change): WireChange[] => {
    const { what } = change;
    if (what.kind !== "text_decided") return [change];
    const stands = what.decision === "accepted" && released.has(what.text);
    const released_in = what.decision === "left_out" ? what.released_in : stands ? round : null;
    if (isAuthority) return [{ ...change, what: { ...what, released_in } }];
    if (released_in === null) return [];
    return [{ ...change, what: { ...what, released_in, sources: null } }];
  });
  return { tender_title: world.finalPolish.tender_title, changes };
}
