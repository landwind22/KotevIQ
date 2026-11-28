import { useTranslation } from "react-i18next";
import type { AuthorityDesk } from "../../bindings/schema";
import { useNow } from "../../shared/core";
import { asLanguage, formatCount, formatPlainDate, tenderToday } from "../../shared/i18n/format";
import { BlockedIcon } from "../../shared/ui/icons";
import { actionBucket } from "./action-bucket";

/** What is still missing, by owner, blockers first (FR-33). */
export function ActionBucket({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const groups = actionBucket(desk);
  const today = tenderToday(useNow(), desk.tender.confirmed?.deadline.tz);
  if (groups.length === 0) return <p className="text-ink-2 text-sm">{t("bucket.empty")}</p>;
  return (
    <ul className="flex flex-col gap-4">
      {groups.map((group) => {
        const who = group.owner?.person ?? t("bucket.unknownOwner");
        const dept = group.owner?.department ? t(`department.${group.owner.department}`) : null;
        return (
          <li key={group.ownerKeyId}>
            <h3 className="flex items-baseline justify-between gap-2 border-rule-strong border-b pb-1 text-sm">
              <span>
                <span className="font-semibold">{who}</span>
                {dept && <span className="text-ink-2">, {dept}</span>}
              </span>
              <span className="whitespace-nowrap text-ink-2 text-xs">
                {t("bucket.count", { n: formatCount(group.items.length, lng) })}
              </span>
            </h3>
            <ul>
              {group.items.map(({ item, requirement, blocker }) => (
                <li
                  key={item.item_id}
                  className={`border-rule border-b px-2 py-2 text-sm ${blocker ? "bg-nogo-wash" : ""}`}
                >
                  {blocker && (
                    <span className="mb-0.5 flex items-center gap-1 font-semibold text-nogo text-xs">
                      <BlockedIcon />
                      {t("bucket.blocker")}
                    </span>
                  )}
                  <p className="font-medium">{item.brief}</p>
                  <p className="text-ink-2 text-xs">
                    {requirement &&
                      t("bucket.clause", { clause: requirement.clause_ref ?? "?", page: requirement.page })}
                    {`, ${t(`missingStatus.${item.status}`)}`}
                    {item.due_date && item.due_date < today ? (
                      <>
                        {", "}
                        <span className="font-semibold text-nogo">
                          {t("bucket.overdue", { date: formatPlainDate(item.due_date, lng) })}
                        </span>
                      </>
                    ) : (
                      item.due_date && `, ${t("bucket.due", { date: formatPlainDate(item.due_date, lng) })}`
                    )}
                  </p>
                </li>
              ))}
            </ul>
          </li>
        );
      })}
    </ul>
  );
}
