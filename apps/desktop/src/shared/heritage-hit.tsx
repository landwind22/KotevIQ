import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { HeritageHit, TenderId } from "../bindings/schema";
import { asLanguage, formatCount, formatPlainDate } from "./i18n/format";
import { OwnershipChip } from "./ownership-chip";
import { ReuseHold } from "./reuse-hold";
import { AlertIcon, ExternalIcon } from "./ui/icons";

/** One passage from the documents that this PC has indexed, with whose it is and where it stands. */
export function HeritageHitRow({
  tenderId,
  hit,
  action,
  children,
}: {
  tenderId: TenderId;
  hit: HeritageHit;
  /** Stands beside the labels, for a screen where the user can act on the passage. */
  action?: ReactNode;
  children?: ReactNode;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  return (
    <li className="flex flex-col gap-1.5 border border-rule bg-paper p-3 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          {hit.origin === "external" ? (
            <span className="inline-flex items-center gap-1 rounded-sm border border-ext bg-ext-wash px-1.5 py-0.5 font-semibold text-ext text-xs">
              <ExternalIcon />
              {t("material.external")}
            </span>
          ) : (
            <span className="rounded-sm border border-rule-strong bg-sheet px-1.5 py-0.5 font-medium text-ink-2 text-xs">
              {t("material.ownRecord")}
            </span>
          )}
          <OwnershipChip ownership={hit.ownership} />
          {hit.age.map((why) => (
            <span key={why} className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
              <AlertIcon />
              {t(`workspace.reuse.age.${why}`)}
            </span>
          ))}
          <span className="font-semibold text-xs">
            {t("workspace.heritageRrf", { score: formatCount(Math.floor(hit.rrf_score_bp / 100), lng) })}
          </span>
        </div>
        {action}
      </div>
      <p className="font-semibold">{hit.title}</p>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{hit.excerpt}</p>
      <p className="text-ink-2 text-xs">
        {[
          hit.source,
          hit.jurisdiction,
          hit.effective_date && t("material.effective", { date: formatPlainDate(hit.effective_date, lng) }),
          hit.doc_date && t("explain.dated", { date: formatPlainDate(hit.doc_date, lng) }),
          hit.expires_on &&
            t(hit.age.includes("expired") ? "explain.expired" : "explain.expires", {
              date: formatPlainDate(hit.expires_on, lng),
            }),
          hit.lexical_rank !== null &&
            hit.semantic_rank !== null &&
            t("workspace.heritageRanks", {
              lex: formatCount(hit.lexical_rank, lng),
              sem: formatCount(hit.semantic_rank, lng),
            }),
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {hit.flags.length + hit.other_clients.length > 0 && <ReuseHold tenderId={tenderId} hit={hit} />}
      {children}
    </li>
  );
}

/** Says how many passages a search found. Screen readers hear this line and not every passage. */
export function HeritageCount({ hits, empty }: { hits: readonly HeritageHit[] | undefined; empty: string }) {
  const { t, i18n } = useTranslation();
  const n = formatCount(hits?.length ?? 0, asLanguage(i18n.language));
  return (
    <>
      <div role="status">
        {hits && (
          <p className="text-ink-2 text-sm">{hits.length === 0 ? empty : t("workspace.heritageFound", { n })}</p>
        )}
      </div>
      {hits?.some((hit) => hit.ownership === "unknown") && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("workspace.ownershipUnknown")}</p>
      )}
    </>
  );
}
