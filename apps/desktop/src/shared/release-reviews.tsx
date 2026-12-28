import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk } from "../bindings/schema";
import { DoubtsLink } from "./doubts";
import { asLanguage, formatCount, formatNames } from "./i18n/format";
import { AlertIcon, GoIcon, UnscoredIcon } from "./ui/icons";

/** An owner or a flag that was right undid the latest round, and the next one is not out yet (UC-10, FR-107). */
export const isSentBack = (desk: AuthorityDesk): boolean =>
  desk.release !== null && (desk.tender.status === "open" || desk.tender.status === "with_authority");

/** Says that the last release no longer counts, who sent it back, and whose new draft is still to come. */
export function SentBackNotice({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  if (desk.release === null || !isSentBack(desk)) return null;
  const names = (list: AuthorityDesk["sections"][number]["department"][]) =>
    formatNames(
      list.map((department) => t(`department.${department}`)),
      lng,
    );
  const sentBack = desk.release.sections.filter((s) => s.review !== null && s.review !== "accepted");
  const waiting = sentBack.filter((s) => !s.new_draft);
  const n = formatCount(desk.release.round, lng);
  if (sentBack.length === 0) {
    return (
      <OpenAgain title={t("releaseReview.flagWasRight", { n })}>
        {t("releaseReview.afterFlag")} <DoubtsLink tenderId={desk.tender.tender_id} />
      </OpenAgain>
    );
  }
  return (
    <OpenAgain title={t("releaseReview.sentBackBy", { n, sections: names(sentBack.map((s) => s.department)) })}>
      {waiting.length > 0
        ? t("releaseReview.noNewDraft", { sections: names(waiting.map((s) => s.department)) })
        : t("releaseReview.newDrafts")}
    </OpenAgain>
  );
}

function OpenAgain({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div role="status" className="flex items-start gap-2 border border-mid bg-mid-wash px-4 py-3 text-ink text-sm">
      <span className="mt-0.5 text-mid">
        <AlertIcon />
      </span>
      <div className="flex max-w-[var(--prose-measure)] flex-col gap-1">
        <p className="font-semibold">{title}</p>
        <p>{children}</p>
      </div>
    </div>
  );
}

/** Which owners have accepted the release that stands, and whom the Authority still waits for. */
export function ReleaseAnswers({ desk }: { desk: AuthorityDesk }) {
  const { t } = useTranslation();
  if (desk.release === null || isSentBack(desk)) return null;
  const owners = new Map(desk.sections.map((s) => [s.section_id, s.owner_key_id]));
  const people = new Map(desk.key_holders.map((k) => [k.key_id, k.person]));
  const complete = desk.release.sections.every((s) => s.review === "accepted");
  return (
    <div className="flex flex-col gap-2 border-rule border-t pt-3">
      <h3 className="font-semibold text-sm">{t("releaseReview.answersTitle")}</h3>
      <ul className="flex flex-col gap-1 text-sm">
        {desk.release.sections.map((s) => {
          const owner = owners.get(s.section_id);
          const person = owner && people.get(owner);
          const accepted = s.review === "accepted";
          return (
            <li key={s.section_id} className="flex flex-wrap items-center gap-x-2">
              <span className={`inline-flex items-center gap-1.5 ${accepted ? "text-go" : "text-ink-2"}`}>
                {accepted ? <GoIcon /> : <UnscoredIcon />}
                {t(accepted ? "releaseReview.answerAccepted" : "releaseReview.answerNone")}
              </span>
              <span>
                {t(`department.${s.department}`)}
                {person && `, ${person}`}
              </span>
            </li>
          );
        })}
      </ul>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
        {t(complete ? "releaseReview.answersComplete" : "releaseReview.answersOpen")}
      </p>
    </div>
  );
}
