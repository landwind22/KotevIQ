// In-app cited source viewer drawer: calls api.openSource and shows the verified display page,
// document SHA-256 fingerprint, readability report and verbatim clauses — never a file path (C-19).
import * as Dialog from "@radix-ui/react-dialog";
import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { DocId, PageNo, SourcePage } from "../../bindings/schema";
import { useApi } from "../core";
import { asLanguage, formatCount } from "../i18n/format";
import { Button } from "./button";
import { DrawerPortal } from "./drawer";
import { BlockedIcon, PageIcon } from "./icons";
import { InlineAlert } from "./notice";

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
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [pageView, setPageView] = useState<SourcePage | null>(null);
  const [failed, setFailed] = useState(false);

  const openViewer = async () => {
    if (loadingRef.current) return;
    loadingRef.current = true;
    setLoading(true);
    setFailed(false);
    try {
      const data = await api.openSource({ docId, page });
      setPageView(data);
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

  return (
    <>
      <Button ref={triggerRef} aria-busy={loading} aria-disabled={loading} onClick={openViewer}>
        <PageIcon />
        {label}
      </Button>
      <Dialog.Root open={open} onOpenChange={setOpen}>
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
                {pageView
                  ? pageView.total_pages !== null
                    ? t("sourceViewer.pageOf", {
                        page: formatCount(pageView.page, lng),
                        total: formatCount(pageView.total_pages, lng),
                      })
                    : t("sourceViewer.pageOnly", { page: formatCount(pageView.page, lng) })
                  : t("sourceViewer.description")}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <Button>{t("explain.close")}</Button>
            </Dialog.Close>
          </div>
          <InlineAlert message={failed ? t("sourceViewer.failed") : null} />
          {pageView && (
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
              </dl>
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
                      <li key={clause.req_id} className="flex flex-col gap-1 border border-rule bg-paper p-3 text-sm">
                        <p className="flex flex-wrap items-center gap-2 text-ink-2 text-xs">
                          <span className="font-semibold text-ink">
                            {t("explain.clause", {
                              clause: clause.clause_ref ?? "?",
                              page: formatCount(pageView.page, lng),
                            })}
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
                      </li>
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
