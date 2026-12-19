// In-app cited source viewer drawer: calls api.openSource and shows the verified display page,
// document SHA-256 fingerprint, readability report and verbatim clauses — never a file path (C-19).
import * as Dialog from "@radix-ui/react-dialog";
import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { DocId, PageNo, SourcePage } from "../../bindings/schema";
import { useApi } from "../core";
import { asLanguage, formatCount } from "../i18n/format";
import { Button } from "./button";
import { BlockedIcon, PageIcon } from "./icons";

export function SourceClauseButton({ docId, page, label }: { docId: DocId; page: PageNo; label: string }) {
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
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-40 bg-scrim" />
          <Dialog.Content
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              triggerRef.current?.focus();
            }}
            className="fixed inset-y-0 right-0 z-50 flex w-full max-w-2xl flex-col gap-4 overflow-y-auto border-rule-strong border-l bg-sheet p-6 shadow-xl"
          >
            <div className="flex items-start justify-between gap-4">
              <div>
                <Dialog.Title className="font-semibold text-xl">
                  {pageView ? pageView.file_name : t("sourceViewer.title")}
                </Dialog.Title>
                <Dialog.Description className="mt-1 text-ink-2 text-sm">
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
            {failed && (
              <div role="alert" className="flex items-center gap-2 border-2 border-nogo bg-nogo-wash p-3 text-sm">
                <BlockedIcon />
                <span className="font-semibold text-nogo">{t("sourceViewer.failed")}</span>
              </div>
            )}
            {pageView && (
              <>
                <dl className="grid grid-cols-1 gap-2 border border-rule-strong bg-paper p-3 text-xs sm:grid-cols-2">
                  <div>
                    <dt className="text-ink-2">{t("sourceViewer.fingerprint")}</dt>
                    <dd className="break-all font-mono">{pageView.sha256}</dd>
                  </div>
                  <div>
                    <dt className="text-ink-2">{t("sourceViewer.readability")}</dt>
                    <dd>
                      {t("sourceViewer.readabilitySummary", {
                        count: pageView.readability.pages_scanned,
                        scanned: formatCount(pageView.readability.pages_scanned, lng),
                        unreadable: formatCount(pageView.readability.pages_unreadable, lng),
                      })}
                      {pageView.readability.ocr_confidence !== null &&
                        ` · ${t("sourceViewer.ocrConfidence", { pct: formatCount(pageView.readability.ocr_confidence, lng) })}`}
                    </dd>
                  </div>
                </dl>
                <section aria-labelledby={excerptId} className="flex flex-col gap-2">
                  <h2 id={excerptId} className="font-semibold text-sm">
                    {t("sourceViewer.excerptHeading")}
                  </h2>
                  <pre className="whitespace-pre-wrap border border-rule-strong bg-paper p-4 font-sans text-sm leading-relaxed">
                    {pageView.page_excerpt}
                  </pre>
                </section>
                {pageView.clauses.length > 0 && (
                  <section aria-labelledby={clausesId} className="flex flex-col gap-2">
                    <h2 id={clausesId} className="font-semibold text-sm">
                      {t("sourceViewer.clausesHeading")}
                    </h2>
                    <ul className="flex flex-col gap-2">
                      {pageView.clauses.map((clause) => (
                        <li key={clause.req_id} className="border border-rule bg-paper p-3 text-sm">
                          <p className="flex flex-wrap items-center gap-2 text-ink-2 text-xs">
                            <span className="font-semibold text-ink">
                              {t("explain.clause", {
                                clause: clause.clause_ref ?? "?",
                                page: formatCount(pageView.page, lng),
                              })}
                            </span>
                            {clause.pass_fail && (
                              <span className="inline-flex items-center gap-1 font-semibold text-nogo">
                                <BlockedIcon />
                                {t("workspace.passFail")}
                              </span>
                            )}
                            <span>{t(`requirementStatus.${clause.status}`)}</span>
                          </p>
                          <p className="mt-1">{clause.quote}</p>
                        </li>
                      ))}
                    </ul>
                  </section>
                )}
              </>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}
