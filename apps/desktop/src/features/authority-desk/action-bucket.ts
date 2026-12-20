import type { AuthorityDesk, KeyHolder, MissingItem, Requirement } from "../../bindings/schema";

type OpenItem = Extract<MissingItem, { status: "open" | "requested" }>;

type BucketItem =
  | {
      kind: "missing_document";
      key: string;
      item: OpenItem;
      requirement: Requirement | undefined;
      /** The core marked this item's requirement as an unmet pass/fail gate. */
      blocker: boolean;
      scoreImpactBp: number;
    }
  | {
      kind: "unmet_requirement";
      key: string;
      requirement: Requirement;
      blocker: boolean;
      scoreImpactBp: number;
    };

export interface OwnerGroup {
  ownerKeyId: string;
  owner: KeyHolder | undefined;
  items: BucketItem[];
  blockers: number;
}

const isOpen = (item: MissingItem): item is OpenItem => item.status === "open" || item.status === "requested";

function dueOf(entry: BucketItem): string {
  return entry.kind === "missing_document" ? (entry.item.due_date ?? "9999") : "9999";
}

function byUrgency(a: BucketItem, b: BucketItem): number {
  if (a.blocker !== b.blocker) return a.blocker ? -1 : 1;
  // ISO dates sort as text; an item with no due date goes last.
  const byDue = dueOf(a).localeCompare(dueOf(b));
  if (byDue !== 0) return byDue;
  return b.scoreImpactBp - a.scoreImpactBp;
}

function marginalImpactBp(
  req: Requirement | undefined,
  currentScore: "zero" | "half" | "full" | undefined,
  totalWeight: number,
): number {
  if (!req?.mandatory || totalWeight <= 0) return 0;
  const missingHalf = currentScore === "full" ? 0 : currentScore === "half" ? 1 : 2;
  if (missingHalf === 0) return 0;
  return Math.min(10_000, Math.floor((missingHalf * req.weight * 10_000) / (totalWeight * 2)));
}

/** What is still missing or unmet, grouped by owner, blockers first (FR-33; mirrors kotev_readiness::action_bucket). */
export function actionBucket(desk: AuthorityDesk): OwnerGroup[] {
  const blocking = new Set(
    desk.readiness.sections.flatMap((s) => s.lines.filter((l) => l.blocks_gate).map((l) => l.req_id)),
  );
  const lineScore = new Map(desk.readiness.sections.flatMap((s) => s.lines.map((l) => [l.req_id, l.score] as const)));
  const totalMandatoryWeight = desk.requirements
    .filter((r) => r.superseded === null && r.mandatory)
    .reduce((sum, r) => sum + r.weight, 0);
  const sections = new Map(desk.sections.map((s) => [s.section_id, s]));
  const requirements = new Map(desk.requirements.map((r) => [r.req_id, r]));
  const owners = new Map(desk.key_holders.map((k) => [k.key_id, k]));
  const groups = new Map<string, OwnerGroup>();
  const hasOpenMissing = new Set<string>();

  const pushTo = (ownerKeyId: KeyHolder["key_id"], entry: BucketItem) => {
    const group = groups.get(ownerKeyId) ?? {
      ownerKeyId,
      owner: owners.get(ownerKeyId),
      items: [],
      blockers: 0,
    };
    group.items.push(entry);
    group.blockers += entry.blocker ? 1 : 0;
    groups.set(ownerKeyId, group);
  };

  for (const item of desk.missing_items.filter(isOpen)) {
    hasOpenMissing.add(item.req_id);
    const requirement = requirements.get(item.req_id);
    pushTo(item.owner_key_id, {
      kind: "missing_document",
      key: item.item_id,
      item,
      requirement,
      blocker: blocking.has(item.req_id),
      scoreImpactBp: marginalImpactBp(requirement, lineScore.get(item.req_id), totalMandatoryWeight),
    });
  }

  for (const req of desk.requirements) {
    if (req.superseded !== null || (!req.mandatory && !req.pass_fail)) continue;
    if (lineScore.get(req.req_id) === "full" || hasOpenMissing.has(req.req_id)) continue;
    const ownerKeyId = sections.get(req.section_id)?.owner_key_id;
    if (!ownerKeyId) continue;
    pushTo(ownerKeyId, {
      kind: "unmet_requirement",
      key: `unmet:${req.req_id}`,
      requirement: req,
      blocker: blocking.has(req.req_id),
      scoreImpactBp: marginalImpactBp(req, lineScore.get(req.req_id), totalMandatoryWeight),
    });
  }

  for (const group of groups.values()) group.items.sort(byUrgency);
  return [...groups.values()].sort((a, b) => b.blockers - a.blockers || b.items.length - a.items.length);
}
