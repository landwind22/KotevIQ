import * as Dialog from "@radix-ui/react-dialog";
import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { DocId, NormalizedBbox, PageNo, SourceCrop, SourcePage } from "../../bindings/schema";
import { useApi } from "../core";
import { asLanguage, formatCount, type Language } from "../i18n/format";
import { Button } from "./button";
import { Chip, type ChipLook } from "./chip";
import { DrawerPortal } from "./drawer";
import { AlertIcon, BlockedIcon, PageIcon } from "./icons";
import { InlineAlert, StatusRegion } from "./notice";

type SourceClause = SourcePage["clauses"][number];
type CriticalField = SourceClause["critical_fields"][number];

const LOW_OCR_THRESHOLD = 85;
const FULL_PAGE_BBOX: NormalizedBbox = [0, 0, 10_000, 10_000];
const HIGH_SEVERITY_REASONS = new Set(["critical_field_lookalike", "suspected_injection", "disqualifier_missed"]);
const REVIEW_REASON_KEYS: ReadonlyMap<
  string,
  | "sourceViewer.reviewReasons.model_unsure"
  | "sourceViewer.reviewReasons.model_error"
  | "sourceViewer.reviewReasons.off_schema"
  | "sourceViewer.reviewReasons.mandatory_disagrees"
  | "sourceViewer.reviewReasons.disqualifier_missed"
  | "sourceViewer.reviewReasons.pass_fail_not_mandatory"
  | "sourceViewer.reviewReasons.condition_not_in_quote"
  | "sourceViewer.reviewReasons.department_disagrees"
  | "sourceViewer.reviewReasons.no_keyword_match"
  | "sourceViewer.reviewReasons.ambiguous_keywords"
  | "sourceViewer.reviewReasons.suspected_injection"
  | "sourceViewer.reviewReasons.ocr_text"
  | "sourceViewer.reviewReasons.no_section_for_department"
  | "sourceViewer.reviewReasons.low_ocr_confidence"
  | "sourceViewer.reviewReasons.critical_field_lookalike"
> = new Map([
  ["model_unsure", "sourceViewer.reviewReasons.model_unsure"],
  ["model_error", "sourceViewer.reviewReasons.model_error"],
  ["off_schema", "sourceViewer.reviewReasons.off_schema"],
  ["mandatory_disagrees", "sourceViewer.reviewReasons.mandatory_disagrees"],
  ["disqualifier_missed", "sourceViewer.reviewReasons.disqualifier_missed"],
  ["pass_fail_not_mandatory", "sourceViewer.reviewReasons.pass_fail_not_mandatory"],
  ["condition_not_in_quote", "sourceViewer.reviewReasons.condition_not_in_quote"],
  ["department_disagrees", "sourceViewer.reviewReasons.department_disagrees"],
  ["no_keyword_match", "sourceViewer.reviewReasons.no_keyword_match"],
  ["ambiguous_keywords", "sourceViewer.reviewReasons.ambiguous_keywords"],
  ["suspected_injection", "sourceViewer.reviewReasons.suspected_injection"],
  ["ocr_text", "sourceViewer.reviewReasons.ocr_text"],
  ["no_section_for_department", "sourceViewer.reviewReasons.no_section_for_department"],
  ["low_ocr_confidence", "sourceViewer.reviewReasons.low_ocr_confidence"],
  ["critical_field_lookalike", "sourceViewer.reviewReasons.critical_field_lookalike"],
]);

const SEVERE_CHIP: ChipLook = { icon: BlockedIcon, className: "border-nogo bg-nogo-wash text-nogo" };
const WARN_CHIP: ChipLook = { icon: AlertIcon, className: "border-mid bg-mid-wash text-mid" };
const LOOKALIKE_CHIP: ChipLook = { icon: AlertIcon, className: "border-nogo bg-nogo-wash text-nogo" };

function cropErrorKey(error: unknown) {
  if (error instanceof CoreRefusal) {
    if (error.code === "conflict") return "sourceViewer.cropConflict" as const;
    if (error.code === "not_found") return "sourceViewer.cropMissing" as const;
    if (error.code === "unavailable") return "sourceViewer.cropUnavailable" as const;
  }
  return "sourceViewer.cropFailed" as const;
}

function keyedCriticalFields(fields: readonly CriticalField[]) {
  const seen = new Map<string, number>();
  return fields.map((field) => {
    const base = `${field.kind}:${field.value}:${field.lookalike ? "l" : "c"}`;
    const count = (seen.get(base) ?? 0) + 1;
    seen.set(base, count);
    return { key: `${base}#${count}`, field };
  });
}

function PageMetadata({
  pageView,
  lng,
  cropLoading,
  onInspectFullPage,
}: {
  pageView: SourcePage;
  lng: Language;
  cropLoading: boolean;
  onInspectFullPage: () => void;
}) {
  const { t } = useTranslation();
  const showProvenance = pageView.page_kind !== null || pageView.page_ocr_used;
  const lowPageOcr = pageView.page_ocr_confidence !== null && pageView.page_ocr_confidence < LOW_OCR_THRESHOLD;
  return (
    <>
      <dl className="grid grid-cols-1 gap-2 border border-rule-strong bg-paper p-3 text-xs sm:grid-cols-2">
        <div>
          <dt className="font-medium text-ink-2">{t("sourceViewer.fingerprint")}</dt>
          <dd className="break-all font-mono">{pageView.sha256}</dd>
        </div>
        <div>
          <dt className="font-medium text-ink-2">{t("sourceViewer.readability")}</dt>
          <dd>
            {t("sourceViewer.readabilitySummary", {
              scanned: t("sourceViewer.readabilityScanned", {
                count: pageView.readability.pages_scanned,
                n: formatCount(pageView.readability.pages_scanned, lng),
              }),
              unreadable: t("sourceViewer.readabilityUnreadable", {
                count: pageView.readability.pages_unreadable,
                n: formatCount(pageView.readability.pages_unreadable, lng),
              }),
            })}
            {pageView.readability.ocr_confidence !== null &&
              ` · ${t("sourceViewer.ocrConfidence", { pct: formatCount(pageView.readability.ocr_confidence, lng) })}`}
          </dd>
        </div>
        {showProvenance && (
          <div className="sm:col-span-2">
            <dt className="font-medium text-ink-2">{t("sourceViewer.pageProvenance")}</dt>
            <dd className="flex flex-wrap items-center gap-2">
              {pageView.page_kind !== null && <span>{t(`sourceViewer.pageKinds.${pageView.page_kind}`)}</span>}
              {pageView.page_ocr_confidence !== null && (
                <span className={`inline-flex items-center gap-1 ${lowPageOcr ? "font-semibold text-mid" : ""}`}>
                  {lowPageOcr && <AlertIcon />}
                  {t("sourceViewer.pageOcrConfidence", { pct: formatCount(pageView.page_ocr_confidence, lng) })}
                </span>
              )}
            </dd>
          </div>
        )}
      </dl>
      {pageView.can_render_crop && (
        <div>
          <Button aria-busy={cropLoading} aria-disabled={cropLoading} onClick={onInspectFullPage}>
            {t("sourceViewer.inspectFullPage")}
          </Button>
        </div>
      )}
    </>
  );
}

function SourceCropInspector({
  crop,
  loading,
  error,
  fullSize,
  lng,
  onToggleZoom,
  onClose,
}: {
  crop: SourceCrop | null;
  loading: boolean;
  error: string | null;
  fullSize: boolean;
  lng: Language;
  onToggleZoom: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const cropId = useId();
  return (
    <div className="flex flex-col gap-2">
      <StatusRegion message={loading ? t("sourceViewer.cropLoading") : null} />
      <InlineAlert message={error} />
      {crop && (
        <section aria-labelledby={cropId} className="flex flex-col gap-2 border border-rule-strong bg-paper p-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 id={cropId} className="font-semibold text-sm">
              {t("sourceViewer.cropHeading")}
            </h3>
            <div className="flex flex-wrap items-center gap-2">
              <Button onClick={onToggleZoom}>{t(fullSize ? "sourceViewer.cropFit" : "sourceViewer.cropZoom")}</Button>
              <Button onClick={onClose}>{t("sourceViewer.cropClose")}</Button>
            </div>
          </div>
          <div className="overflow-auto border border-rule bg-sheet p-2">
            <img
              src={`data:image/png;base64,${crop.png_base64}`}
              alt={t("sourceViewer.cropAlt", { page: formatCount(crop.page, lng) })}
              className={fullSize ? "max-w-none" : "h-auto max-w-full"}
            />
          </div>
          <p className="font-mono text-ink-2 text-xs">
            {t("sourceViewer.cropMeta", {
              width: formatCount(crop.width, lng),
              height: formatCount(crop.height, lng),
              hash: crop.sha256.slice(0, 12),
            })}
          </p>
        </section>
      )}
    </div>
  );
}

function SourceClauseItem({
  clause,
  page,
  lng,
  canRenderCrop,
  cropLoading,
  onInspectCrop,
}: {
  clause: SourceClause;
  page: PageNo;
  lng: Language;
  canRenderCrop: boolean;
  cropLoading: boolean;
  onInspectCrop: (bbox: NormalizedBbox) => void;
}) {
  const { t } = useTranslation();
  return (
    <li className="flex flex-col gap-2 border border-rule bg-paper p-3 text-sm">
      <p className="flex flex-wrap items-center gap-2 text-ink-2 text-xs">
        <span className="font-semibold text-ink">
          {t("explain.clause", { clause: clause.clause_ref ?? "?", page: formatCount(page, lng) })}
        </span>
        {clause.is_gate && (
          <span className="inline-flex items-center gap-1 font-semibold text-nogo">
            <BlockedIcon />
            {t("workspace.passFail")}
          </span>
        )}
        <span>{t(`requirementStatus.${clause.status}`)}</span>
      </p>
      <p className="max-w-[var(--prose-measure)]">{clause.quote}</p>
      {clause.review_reasons.length > 0 && (
        <ul aria-label={t("sourceViewer.reviewReasonsHeading")} className="flex flex-wrap gap-1.5">
          {clause.review_reasons.map((reason) => {
            const labelKey = REVIEW_REASON_KEYS.get(reason);
            return (
              <li key={reason}>
                <Chip wrap look={HIGH_SEVERITY_REASONS.has(reason) ? SEVERE_CHIP : WARN_CHIP}>
                  {labelKey ? t(labelKey) : reason}
                </Chip>
              </li>
            );
          })}
        </ul>
      )}
      {clause.critical_fields.length > 0 && (
        <ul aria-label={t("sourceViewer.criticalFieldsHeading")} className="flex flex-wrap gap-2">
          {keyedCriticalFields(clause.critical_fields).map(({ key, field }) => (
            <li
              key={key}
              className="inline-flex flex-wrap items-center gap-1.5 border border-rule bg-sheet px-2 py-1 text-xs"
            >
              <span className="text-ink-2">{t(`sourceViewer.criticalFieldKinds.${field.kind}`)}</span>
              <span className="font-mono font-semibold text-ink">{field.value}</span>
              {field.lookalike && (
                <Chip wrap look={LOOKALIKE_CHIP}>
                  {t("sourceViewer.lookalikeBadge")}
                </Chip>
              )}
            </li>
          ))}
        </ul>
      )}
      {canRenderCrop && (
        <div>
          <Button
            aria-busy={cropLoading}
            aria-disabled={cropLoading}
            onClick={() => onInspectCrop(clause.crop_bbox ?? FULL_PAGE_BBOX)}
          >
            {t("sourceViewer.inspectClauseCrop")}
          </Button>
        </div>
      )}
    </li>
  );
}

function DrawerSubtitle({ pageView, lng }: { pageView: SourcePage | null; lng: Language }) {
  const { t } = useTranslation();
  if (!pageView) return <>{t("sourceViewer.description")}</>;
  if (pageView.total_pages !== null) {
    return (
      <>
        {t("sourceViewer.pageOf", {
          page: formatCount(pageView.page, lng),
          total: formatCount(pageView.total_pages, lng),
        })}
      </>
    );
  }
  return <>{t("sourceViewer.pageOnly", { page: formatCount(pageView.page, lng) })}</>;
}

export function SourceClauseButton({
  docId,
  page,
  label,
  nested = false,
}: {
  docId: DocId;
  page: PageNo;
  label: string;
  nested?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const excerptId = useId();
  const clausesId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const loadingRef = useRef(false);
  const cropLoadingRef = useRef(false);
  const cropTokenRef = useRef(0);
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [pageView, setPageView] = useState<SourcePage | null>(null);
  const [failed, setFailed] = useState(false);
  const [crop, setCrop] = useState<SourceCrop | null>(null);
  const [cropLoading, setCropLoading] = useState(false);
  const [cropError, setCropError] = useState<string | null>(null);
  const [cropFullSize, setCropFullSize] = useState(false);

  const resetCrop = () => {
    cropTokenRef.current += 1;
    cropLoadingRef.current = false;
    setCrop(null);
    setCropLoading(false);
    setCropError(null);
    setCropFullSize(false);
  };

  const openViewer = async () => {
    if (loadingRef.current) return;
    loadingRef.current = true;
    resetCrop();
    setLoading(true);
    setFailed(false);
    try {
      setPageView(await api.openSource({ docId, page }));
      setOpen(true);
    } catch {
      setPageView(null);
      setFailed(true);
      setOpen(true);
    } finally {
      loadingRef.current = false;
      setLoading(false);
    }
  };

  const inspectCrop = async (bbox: NormalizedBbox) => {
    if (!pageView || cropLoadingRef.current) return;
    cropLoadingRef.current = true;
    const token = cropTokenRef.current + 1;
    cropTokenRef.current = token;
    setCrop(null);
    setCropError(null);
    setCropFullSize(false);
    setCropLoading(true);
    try {
      const result = await api.renderSourceCrop({ docId: pageView.doc_id, page: pageView.page, bbox, maxWidth: 960 });
      if (cropTokenRef.current === token) setCrop(result);
    } catch (error) {
      if (cropTokenRef.current === token) setCropError(t(cropErrorKey(error)));
    } finally {
      if (cropTokenRef.current === token) {
        cropLoadingRef.current = false;
        setCropLoading(false);
      }
    }
  };

  return (
    <>
      <Button ref={triggerRef} aria-busy={loading} aria-disabled={loading} onClick={openViewer}>
        <PageIcon />
        {label}
      </Button>
      <Dialog.Root
        open={open}
        onOpenChange={(next) => {
          if (!next) resetCrop();
          setOpen(next);
        }}
      >
        <DrawerPortal
          nested={nested}
          maxWidth="max-w-2xl"
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            triggerRef.current?.focus();
          }}
        >
          <div className="flex items-start justify-between gap-4">
            <div className="flex flex-col gap-1">
              <Dialog.Title className="font-semibold text-xl leading-tight">
                {pageView ? pageView.file_name : t("sourceViewer.title")}
              </Dialog.Title>
              <Dialog.Description className="text-ink-2 text-sm">
                <DrawerSubtitle pageView={pageView} lng={lng} />
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <Button>{t("explain.close")}</Button>
            </Dialog.Close>
          </div>
          <InlineAlert message={failed ? t("sourceViewer.failed") : null} />
          {pageView && (
            <>
              <PageMetadata
                pageView={pageView}
                lng={lng}
                cropLoading={cropLoading}
                onInspectFullPage={() => void inspectCrop(FULL_PAGE_BBOX)}
              />
              <SourceCropInspector
                crop={crop}
                loading={cropLoading}
                error={cropError}
                fullSize={cropFullSize}
                lng={lng}
                onToggleZoom={() => setCropFullSize((prev) => !prev)}
                onClose={resetCrop}
              />
              <section aria-labelledby={excerptId} className="flex flex-col gap-2">
                <h3 id={excerptId} className="font-semibold text-sm">
                  {t("sourceViewer.excerptHeading")}
                </h3>
                {pageView.page_text === null ? (
                  <p className="max-w-[var(--prose-measure)] text-sm">{t("sourceViewer.noText")}</p>
                ) : (
                  <pre className="whitespace-pre-wrap border border-rule-strong bg-paper p-4 font-sans text-sm leading-relaxed">
                    {pageView.page_text}
                  </pre>
                )}
              </section>
              {pageView.clauses.length > 0 && (
                <section aria-labelledby={clausesId} className="flex flex-col gap-2">
                  <h3 id={clausesId} className="font-semibold text-sm">
                    {t("sourceViewer.clausesHeading")}
                  </h3>
                  <ul className="flex flex-col gap-2">
                    {pageView.clauses.map((clause) => (
                      <SourceClauseItem
                        key={clause.req_id}
                        clause={clause}
                        page={pageView.page}
                        lng={lng}
                        canRenderCrop={pageView.can_render_crop}
                        cropLoading={cropLoading}
                        onInspectCrop={(bbox) => void inspectCrop(bbox)}
                      />
                    ))}
                  </ul>
                </section>
              )}
            </>
          )}
        </DrawerPortal>
      </Dialog.Root>
    </>
  );
}
