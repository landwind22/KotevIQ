import { useTranslation } from "react-i18next";
import type { Recurring } from "../bindings/schema";
import { asLanguage, formatCount } from "./i18n/format";
import { AlertIcon } from "./ui/icons";

/** What came back in the bids before this one, with what to do about it (FR-108). */
export function RecurringWeaknesses({
  found,
  withDepartment = false,
}: {
  found: readonly Recurring[];
  withDepartment?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  return (
    <ul className="flex flex-col">
      {found.map(({ department, weakness, submissions, of, trend, in_this_bid }) => (
        <li
          key={`${department}/${weakness}`}
          className="flex flex-col gap-1 border-rule border-b py-2.5 text-sm first:pt-0 last:border-b-0 last:pb-0"
        >
          <p className="font-semibold">
            {withDepartment
              ? t("learning.quality.withDepartment", {
                  department: t(`department.${department}`),
                  name: t(`learning.weakness.${weakness}.name`),
                })
              : t(`learning.weakness.${weakness}.name`)}
          </p>
          <p className="text-ink-2">
            {t("learning.quality.often", { n: formatCount(submissions, lng), of: formatCount(of, lng) })}
            {trend !== "unknown" && ` ${t(`learning.quality.trend.${trend}`)}`}
          </p>
          {in_this_bid > 0 && (
            <p className="flex items-center gap-1.5 font-medium text-mid">
              <AlertIcon />
              {t("learning.quality.now", { count: in_this_bid, n: formatCount(in_this_bid, lng) })}
            </p>
          )}
          <p className="max-w-[var(--prose-measure)]">{t(`learning.weakness.${weakness}.todo`)}</p>
        </li>
      ))}
    </ul>
  );
}
