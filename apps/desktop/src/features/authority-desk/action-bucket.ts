import { counts, QUARTERS } from "../../bindings/gates";
import {
  type AuthorityDesk,
  isOpenCritical,
  type KeyHolder,
  type Requirement,
  type Score,
} from "../../bindings/schema";
import { type OpenItem, openItems } from "../../shared/missing-items";

type BucketItem =
  | {
      kind: "missing_document";
      key: string;
      item: OpenItem;
      requirement: Requirement | undefined;
      /** The requirement of this item keeps the bid from going out: an open gate, or a critical one at zero. */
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

function byUrgency(a: BucketItem, b: BucketItem): number {
  // Everything is due on the same day, so only what an item can do to the bid orders the list.
  if (a.blocker !== b.blocker) return a.blocker ? -1 : 1;
  return b.scoreImpactBp - a.scoreImpactBp;
}

function marginalImpactBp(req: Requirement | undefined, currentScore: Score | undefined, totalWeight: number): number {
  if (!req || !counts(req) || totalWeight <= 0) return 0;
  const missing = QUARTERS.full - QUARTERS[currentScore ?? "zero"];
  return Math.min(10_000, Math.floor((missing * req.weight * 10_000) / (totalWeight * QUARTERS.full)));
}

/** What is still missing or unmet, grouped by owner, stoppers first (FR-33; mirrors kotev_readiness::action_bucket). */
export function actionBucket(desk: AuthorityDesk): OwnerGroup[] {
  const blocking = new Set(
    desk.readiness.sections.flatMap((s) =>
      s.lines.filter((l) => l.blocks_gate || isOpenCritical(l)).map((l) => l.req_id),
    ),
  );
  const lineScore = new Map(desk.readiness.sections.flatMap((s) => s.lines.map((l) => [l.req_id, l.score] as const)));
  const totalWeight = desk.requirements
    .filter((r) => r.superseded === null && counts(r))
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

  for (const item of openItems(desk)) {
    hasOpenMissing.add(item.req_id);
    const requirement = requirements.get(item.req_id);
    pushTo(item.owner_key_id, {
      kind: "missing_document",
      key: item.item_id,
      item,
      requirement,
      blocker: blocking.has(item.req_id),
      scoreImpactBp: marginalImpactBp(requirement, lineScore.get(item.req_id), totalWeight),
    });
  }

  for (const req of desk.requirements) {
    if (req.superseded !== null || !counts(req)) continue;
    if (lineScore.get(req.req_id) === "full" || hasOpenMissing.has(req.req_id)) continue;
    const ownerKeyId = sections.get(req.section_id)?.owner_key_id;
    if (!ownerKeyId) continue;
    pushTo(ownerKeyId, {
      kind: "unmet_requirement",
      key: `unmet:${req.req_id}`,
      requirement: req,
      blocker: blocking.has(req.req_id),
      scoreImpactBp: marginalImpactBp(req, lineScore.get(req.req_id), totalWeight),
    });
  }

  for (const group of groups.values()) group.items.sort(byUrgency);
  return [...groups.values()].sort((a, b) => b.blockers - a.blockers || b.items.length - a.items.length);
}
