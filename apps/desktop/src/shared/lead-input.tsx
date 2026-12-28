import { useTranslation } from "react-i18next";
import type { LeadInput } from "../bindings/schema";
import { useSession } from "./core";
import { asLanguage, formatCount, formatInstant } from "./i18n/format";

type LeadDraft = LeadInput["drafts"][number];

function Draft({ draft }: { draft: LeadDraft }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  return (
    <div className="flex flex-col gap-1">
      <p className="text-ink-2 text-xs">
        {t("leadInput.draft", {
          n: formatCount(draft.seq, lng),
          person: draft.by_person,
          time: formatInstant(draft.published_at, session.time_zone, lng),
        })}{" "}
        {draft.status === null
          ? t("leadInput.noStatus")
          : t("leadInput.status", { status: t(`requirementStatus.${draft.status}`) })}
      </p>
      {draft.passage.kind === "closest" ? (
        <blockquote className="max-w-[var(--prose-measure)] whitespace-pre-line break-words border-rule-strong border-l-2 pl-3 text-sm">
          {draft.passage.text}
        </blockquote>
      ) : (
        <p className="max-w-[var(--prose-measure)] text-sm">{t(`leadInput.passage.${draft.passage.kind}`)}</p>
      )}
    </div>
  );
}

/** What the lead of a section had published about one clause: the draft that counted, and older ones that differ. */
export function LeadInputNote({ lead }: { lead: LeadInput }) {
  const { t, i18n } = useTranslation();
  const [counted, ...earlier] = lead.drafts;
  if (!counted) return <p className="text-sm">{t("leadInput.none", { person: lead.owner })}</p>;
  return (
    <div className="flex flex-col gap-2">
      <Draft draft={counted} />
      {earlier.length > 0 && (
        <details className="text-sm">
          <summary className="min-h-[var(--control-min-h)] cursor-pointer content-center text-ink-2 text-xs">
            {t("leadInput.earlier", {
              count: earlier.length,
              n: formatCount(earlier.length, asLanguage(i18n.language)),
            })}
          </summary>
          <div className="flex flex-col gap-3 pt-1">
            {earlier.map((draft) => (
              <Draft key={draft.seq} draft={draft} />
            ))}
          </div>
        </details>
      )}
    </div>
  );
}
