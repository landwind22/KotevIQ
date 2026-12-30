import { useTranslation } from "react-i18next";
import type { LibraryPassage } from "../bindings/schema";
import { asLanguage, formatPlainDate } from "./i18n/format";
import { ExternalLabel } from "./ui/external-label";

/** Whose rule a public source is, since when, and what its licence allows. */
export function LibrarySourceFacts({ source }: Pick<LibraryPassage, "source">) {
  const { t, i18n } = useTranslation();
  const { jurisdiction, effective_date, licence, redistribution } = source;
  const facts = [
    jurisdiction ?? t("library.anyCountry"),
    effective_date && t("material.effective", { date: formatPlainDate(effective_date, asLanguage(i18n.language)) }),
    t("library.licence", { licence, redistribution }),
  ];
  return <p className="wrap-anywhere text-ink-2 text-xs">{facts.filter(Boolean).join(" · ")}</p>;
}

/** What a search found in the Reference Library. It is public text, so there is nothing to attach or offer. */
export function LibraryPassages({ passages }: { passages: readonly LibraryPassage[] }) {
  const { t } = useTranslation();
  if (passages.length === 0) return null;
  return (
    <section aria-label={t("library.found")} className="flex flex-col gap-2">
      <h3 className="font-semibold text-sm">{t("library.found")}</h3>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("library.foundHint")}</p>
      <ul className="flex flex-col gap-2">
        {passages.map(({ source, excerpt }) => (
          <li
            key={`${source.name}-${excerpt}`}
            className="flex flex-col items-start gap-1.5 border border-rule bg-paper p-3 text-sm"
          >
            <ExternalLabel />
            <p className="wrap-anywhere font-semibold">{source.name}</p>
            <p className="wrap-anywhere max-w-[var(--prose-measure)] text-ink-2 text-xs">{excerpt}</p>
            <LibrarySourceFacts source={source} />
          </li>
        ))}
      </ul>
    </section>
  );
}
