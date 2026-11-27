import type { AuthorityDesk, KeyHolder, MissingItem, Requirement } from "../../bindings/schema";

type OpenItem = Extract<MissingItem, { status: "open" | "requested" }>;

interface BucketItem {
  item: OpenItem;
  requirement: Requirement | undefined;
  /** The core marked this item's requirement as an unmet pass/fail gate. */
  blocker: boolean;
}

export interface OwnerGroup {
  ownerKeyId: string;
  owner: KeyHolder | undefined;
  items: BucketItem[];
  blockers: number;
}

const isOpen = (item: MissingItem): item is OpenItem => item.status === "open" || item.status === "requested";

function byUrgency(a: BucketItem, b: BucketItem): number {
  if (a.blocker !== b.blocker) return a.blocker ? -1 : 1;
  // ISO dates sort as text; an item with no due date goes last.
  return (a.item.due_date ?? "9999").localeCompare(b.item.due_date ?? "9999");
}

/** What is still missing, grouped by owner, blockers first (FR-33). */
export function actionBucket(desk: AuthorityDesk): OwnerGroup[] {
  const blocking = new Set(
    desk.readiness.sections.flatMap((s) => s.lines.filter((l) => l.blocks_gate).map((l) => l.req_id)),
  );
  const requirements = new Map(desk.requirements.map((r) => [r.req_id, r]));
  const owners = new Map(desk.key_holders.map((k) => [k.key_id, k]));
  const groups = new Map<string, OwnerGroup>();
  for (const item of desk.missing_items.filter(isOpen)) {
    const group = groups.get(item.owner_key_id) ?? {
      ownerKeyId: item.owner_key_id,
      owner: owners.get(item.owner_key_id),
      items: [],
      blockers: 0,
    };
    const blocker = blocking.has(item.req_id);
    group.items.push({ item, requirement: requirements.get(item.req_id), blocker });
    group.blockers += blocker ? 1 : 0;
    groups.set(item.owner_key_id, group);
  }
  for (const group of groups.values()) group.items.sort(byUrgency);
  return [...groups.values()].sort((a, b) => b.blockers - a.blockers || b.items.length - a.items.length);
}
