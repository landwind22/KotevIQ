import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, PlainDate } from "../../bindings/schema";
import { useNow, useSession } from "../../shared/core";
import {
  asLanguage,
  formatCount,
  formatPercent,
  formatPlainDate,
  type Language,
  tenderToday,
} from "../../shared/i18n/format";
import { AskedForButton, isBeforeSubmission } from "../../shared/missing-items";
import { BlockedIcon } from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { PanelFeedback } from "../../shared/ui/notice";
import { actionBucket, type OwnerGroup } from "./action-bucket";
import { WaiveItem } from "./WaiveItem";

type BucketEntry = OwnerGroup["items"][number];

/** What every row needs to act: the tender, and where to say what came of it. */
type RowContext = {
  tender: AuthorityDesk["tender"];
  today: PlainDate;
  lng: Language;
  onWaived: (brief: string) => void;
  onOutcome: (failure: string | null) => void;
};

function MissingDueText({ dueDate, today, lng }: { dueDate: PlainDate | null; today: PlainDate; lng: Language }) {
  const { t } = useTranslation();
  if (!dueDate) return null;
  if (dueDate < today) {
    return (
      <>
        {", "}
        <span className="inline-flex items-center gap-1 font-semibold text-nogo">
          <BlockedIcon />
          {t("bucket.overdue", { date: formatPlainDate(dueDate, lng) })}
        </span>
      </>
    );
  }
  return <>{`, ${t("bucket.due", { date: formatPlainDate(dueDate, lng) })}`}</>;
}

function BucketEntryRow({ entry, tender, today, lng, onWaived, onOutcome }: { entry: BucketEntry } & RowContext) {
  const { t } = useTranslation();
  const { role } = useSession();
  return (
    <li
      className={`flex flex-col gap-0.5 border-rule border-b px-2 py-2.5 text-sm ${entry.blocker ? "bg-nogo-wash" : ""}`}
    >
      {entry.blocker && (
        <span className="inline-flex items-center gap-1 font-semibold text-nogo text-xs">
          <BlockedIcon />
          {t("bucket.blocker")}
        </span>
      )}
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <p className="font-medium">{entry.kind === "missing_document" ? entry.item.brief : entry.requirement.quote}</p>
        {entry.scoreImpactBp > 0 && (
          <span className="shrink-0 rounded-sm border border-rule-strong bg-paper px-1.5 py-0.5 font-mono font-semibold text-ink text-xs">
            {t("bucket.scoreImpact", { pct: formatPercent(entry.scoreImpactBp, lng) })}
          </span>
        )}
      </div>
      <p className="text-ink-2 text-xs">
        {entry.requirement &&
          t("bucket.clause", {
            clause: entry.requirement.clause_ref ?? "?",
            page: formatCount(entry.requirement.page, lng),
          })}
        {entry.kind === "missing_document" ? (
          <>
            {`, ${t(`missingStatus.${entry.item.status}`)}`}
            <MissingDueText dueDate={entry.item.due_date} today={today} lng={lng} />
          </>
        ) : (
          `, ${t("bucket.unmetRequirement")}`
        )}
      </p>
      {entry.kind === "missing_document" && isBeforeSubmission(tender.status) && (
        <div className="flex flex-wrap items-center gap-2 pt-1">
          <AskedForButton tenderId={tender.tender_id} item={entry.item} onOutcome={onOutcome} />
          {role === "authority" && <WaiveItem tenderId={tender.tender_id} item={entry.item} onWaived={onWaived} />}
        </div>
      )}
    </li>
  );
}

/** One owner's items, few enough at a time that the next owner stays in reach. */
function OwnerItems({ items, ...context }: { items: OwnerGroup["items"] } & RowContext) {
  const list = useFirstRows(items, { step: 5 });
  return (
    <>
      <ul>
        {list.rows.map((entry) => (
          <BucketEntryRow key={entry.key} entry={entry} {...context} />
        ))}
      </ul>
      <MoreRows list={list} />
    </>
  );
}

/** What is still missing, by owner, blockers first (FR-33). */
export function ActionBucket({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const groups = actionBucket(desk);
  const today = tenderToday(useNow(), desk.tender.confirmed?.deadline.tz);
  const outcome = useRef<HTMLDivElement>(null);
  const [{ notice, failure }, setOutcome] = useState<Record<"notice" | "failure", string | null>>({
    notice: null,
    failure: null,
  });
  const onOutcome = (failed: string | null) => setOutcome({ notice: null, failure: failed });
  const onWaived = (brief: string) => {
    setOutcome({ notice: t("missingItem.waived", { brief }), failure: null });
    // The row of the item goes away with the focus in it.
    outcome.current?.focus({ preventScroll: true });
  };
  return (
    <>
      {groups.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("bucket.empty")}</p>
      ) : (
        <ul className="flex flex-col gap-4">
          {groups.map((group) => {
            const who = group.owner?.person ?? t("bucket.unknownOwner");
            const dept = group.owner?.department ? t(`department.${group.owner.department}`) : null;
            return (
              <li key={group.ownerKeyId} className="flex flex-col gap-2">
                <h3 className="flex items-baseline justify-between gap-2 border-rule-strong border-b pb-1 font-semibold text-sm">
                  <span>
                    <span>{who}</span>
                    {dept && <span className="font-normal text-ink-2">, {dept}</span>}
                  </span>
                  <span className="whitespace-nowrap font-normal text-ink-2 text-xs">
                    {t("bucket.count", { n: formatCount(group.items.length, lng) })}
                  </span>
                </h3>
                <OwnerItems
                  items={group.items}
                  tender={desk.tender}
                  today={today}
                  lng={lng}
                  onWaived={onWaived}
                  onOutcome={onOutcome}
                />
              </li>
            );
          })}
        </ul>
      )}
      <div ref={outcome} tabIndex={-1} className="sticky bottom-0">
        <PanelFeedback notice={notice} error={failure} />
      </div>
    </>
  );
}
