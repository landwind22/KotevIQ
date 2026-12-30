import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount } from "../../shared/i18n/format";
import { RecurringWeaknesses } from "../../shared/recurring-weaknesses";
import { InlineAlert } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** Submission Quality Learning: what our own bids were weak in at their release, whoever won (FR-108). */
export function SubmissionQualityPanel({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const { data, isError } = useQuery({
    // Below the key of the readiness, so that whatever changes an answer reads this again too.
    queryKey: ["readiness-detail", tenderId, "quality"],
    queryFn: () => api.submissionQuality({ tenderId }),
    staleTime: 0,
  });
  return (
    <Panel title={t("learning.quality.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("learning.quality.body")}</p>
      <InlineAlert message={isError ? t("learning.failed") : null} />
      {data && data.recurring.length > 0 && <RecurringWeaknesses found={data.recurring} withDepartment />}
      {data?.recurring.length === 0 && (
        <p className="text-sm">
          {data.submissions === 0
            ? t("learning.quality.tooFewNone")
            : data.submissions === 1
              ? t("learning.quality.tooFewOne", { n: formatCount(data.submissions, lng) })
              : t("learning.quality.nothing", { n: formatCount(data.submissions, lng) })}
        </p>
      )}
    </Panel>
  );
}
