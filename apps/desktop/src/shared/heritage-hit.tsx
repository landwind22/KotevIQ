import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { HeritageHit } from "../bindings/schema";
import { useHeritageFolders } from "./heritage-folders";
import { asLanguage, formatCount, formatPlainDate } from "./i18n/format";
import { OwnershipChip } from "./ownership-chip";
import { ReuseHold } from "./reuse-hold";
import { Chip, type ChipLook } from "./ui/chip";
import { AlertIcon, PageIcon } from "./ui/icons";

const LOW_OCR_THRESHOLD = 85;
const OCR_LOW_LOOK: ChipLook = { icon: AlertIcon, className: "border-mid bg-mid-wash text-mid" };
const OCR_LOOK: ChipLook = { icon: PageIcon, className: "border-rule-strong bg-sheet text-ink-2" };

/** One passage from the documents that this PC has indexed, with whose it is and where it stands. */
export function HeritageHitRow({
  hit,
  action,
  children,
}: {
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
          <span className="rounded-sm border border-rule-strong bg-sheet px-1.5 py-0.5 font-medium text-ink-2 text-xs">
            {t("material.ownRecord")}
          </span>
          <OwnershipChip ownership={hit.ownership} />
          {hit.ocr_used && (
            <Chip
              look={hit.ocr_confidence !== null && hit.ocr_confidence < LOW_OCR_THRESHOLD ? OCR_LOW_LOOK : OCR_LOOK}
            >
              {hit.ocr_confidence === null
                ? t("workspace.reuse.ocrScanned")
                : t(
                    hit.ocr_confidence < LOW_OCR_THRESHOLD
                      ? "workspace.reuse.ocrLowConfidence"
                      : "workspace.reuse.ocrConfidence",
                    { pct: formatCount(hit.ocr_confidence, lng) },
                  )}
            </Chip>
          )}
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
      {hit.ocr_used && hit.ocr_confidence !== null && hit.ocr_confidence < LOW_OCR_THRESHOLD && (
        <p className="max-w-[var(--prose-measure)] text-mid text-xs">{t("workspace.reuse.ocrVerifyHint")}</p>
      )}
      {hit.flags.length + hit.other_clients.length > 0 && <ReuseHold hit={hit} />}
      {children}
    </li>
  );
}

/** Says how many passages a search found. Screen readers hear this line and not every passage. */
export function HeritageCount({
  hits,
  library,
  empty,
  noFolder,
}: {
  hits: readonly HeritageHit[] | undefined;
  /** The number of passages that the search found in the Reference Library. */
  library: number;
  empty: string;
  /** Stands in for `empty` when this PC searches no folder. It names the screen that has the folders. */
  noFolder: string;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const n = formatCount(hits?.length ?? 0, lng);
  const folders = useHeritageFolders().data?.scopes;
  const nothing = folders?.every((folder) => folder.rule === "exclude") ? noFolder : empty;
  return (
    <>
      <div role="status">
        {hits && (
          <p className="text-ink-2 text-sm">{hits.length === 0 ? nothing : t("workspace.heritageFound", { n })}</p>
        )}
        {library > 0 && <p className="text-ink-2 text-sm">{t("library.count", { n: formatCount(library, lng) })}</p>}
      </div>
      {hits?.some((hit) => hit.ownership === "unknown") && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("workspace.ownershipUnknown")}</p>
      )}
    </>
  );
}
