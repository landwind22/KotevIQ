import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type {
  DocId,
  IndexSummary,
  IngestResult,
  InterrogationAnswer,
  OperationsOverview,
  TenderId,
  TenderOutcome,
} from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant, formatPercent, type Language } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { AlertIcon, GoIcon, NoGoIcon, SearchIcon } from "../../shared/ui/icons";

function downloadText(filename: string, mime: string, content: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

function SecurityPostureSection({
  overview,
  lng,
  onLockMutated,
  onAnnounce,
}: {
  overview: OperationsOverview;
  lng: Language;
  onLockMutated: () => void;
  onAnnounce: (msg: string) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const headingId = useId();
  const [passcode, setPasscode] = useState("");
  const [timeoutMin, setTimeoutMin] = useState(String(overview.app_lock.timeout_minutes));

  const lockMutation = useMutation({
    mutationFn: (vars: { action: "configure" | "lock"; code: string | null; timeout: number | null }) =>
      api.appLockAction({ action: vars.action, passcode: vars.code, timeoutMinutes: vars.timeout }),
    onSuccess: (status, vars) => {
      setPasscode("");
      if (vars.action === "lock") {
        void queryClient.cancelQueries();
        void navigate({ to: "/locked", replace: true }).then(() => {
          queryClient.removeQueries();
        });
        return;
      }
      onLockMutated();
      onAnnounce(t("operations.lock.configuredNotice", { min: formatCount(status.timeout_minutes, lng) }));
    },
    onError: (err) => {
      if (!(err instanceof CoreRefusal && err.code === "denied")) onAnnounce(t("operations.lock.invalidPasscode"));
    },
  });

  const handleLockSubmit = (e: FormEvent) => {
    e.preventDefault();
    const parsedTimeout = Number.parseInt(timeoutMin, 10);
    lockMutation.mutate({
      action: "configure",
      code: passcode,
      timeout: Number.isNaN(parsedTimeout) ? 15 : parsedTimeout,
    });
  };

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <h2 id={headingId} className="mb-3 font-semibold text-lg">
        {t("operations.securityTitle")}
      </h2>
      <div className="grid gap-3 md:grid-cols-3">
        <div className="border border-rule bg-paper p-3">
          <p className="text-ink-2 text-xs">{t("operations.diskEncryptionLabel")}</p>
          <div className="mt-1 flex items-center gap-2">
            <Chip
              look={
                overview.disk_encryption.encrypted
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
              }
            >
              {overview.disk_encryption.encrypted ? t("operations.diskEncrypted") : t("operations.diskUnencrypted")}
            </Chip>
          </div>
          <p className="mt-1 font-mono text-ink-2 text-xs">{overview.disk_encryption.method}</p>
        </div>

        <div className="border border-rule bg-paper p-3">
          <p className="text-ink-2 text-xs">{t("operations.auditChainLabel")}</p>
          <div className="mt-1 flex items-center gap-2">
            <Chip
              look={
                overview.audit_chain_valid
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" }
              }
            >
              {overview.audit_chain_valid ? t("operations.auditValid") : t("operations.auditBroken")}
            </Chip>
          </div>
          <p className="mt-1 text-ink-2 text-xs">
            {t("operations.externalSends", { n: formatCount(overview.external_send_count, lng) })}
          </p>
        </div>

        <div className="border border-rule bg-paper p-3">
          <p className="text-ink-2 text-xs">{t("operations.challengeLabel")}</p>
          <p className="mt-1 break-all font-mono text-ink text-xs">{overview.activation_challenge}</p>
        </div>
      </div>

      <div className="mt-4 border-rule border-t pt-3">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold text-sm">{t("operations.lock.title")}</h3>
          <Chip
            look={
              overview.app_lock.configured
                ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
            }
          >
            {overview.app_lock.configured
              ? t("operations.lock.stateReady", { min: formatCount(overview.app_lock.timeout_minutes, lng) })
              : t("operations.lock.stateUnconfigured")}
          </Chip>
        </div>

        <form onSubmit={handleLockSubmit} className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs">
            <span className="font-medium text-ink-2">{t("operations.lock.passcodeLabel")}</span>
            <input
              type="password"
              value={passcode}
              onChange={(e) => setPasscode(e.target.value)}
              minLength={6}
              required
              className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
            />
          </label>
          <label className="flex flex-col gap-1 text-xs">
            <span className="font-medium text-ink-2">{t("operations.lock.timeoutLabel")}</span>
            <input
              type="number"
              min={1}
              max={240}
              value={timeoutMin}
              onChange={(e) => setTimeoutMin(e.target.value)}
              className="min-h-8 w-24 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
            />
          </label>
          <Button type="submit" disabled={lockMutation.isPending}>
            {t("operations.lock.saveButton")}
          </Button>
          {overview.app_lock.configured && (
            <Button
              type="button"
              onClick={() => lockMutation.mutate({ action: "lock", code: null, timeout: null })}
              disabled={lockMutation.isPending}
            >
              {t("operations.lock.lockNowButton")}
            </Button>
          )}
        </form>
      </div>
    </section>
  );
}

function InterrogationSection({ tenderId, lng }: { tenderId: TenderId; lng: Language }) {
  const { t } = useTranslation();
  const api = useApi();
  const headingId = useId();
  const [question, setQuestion] = useState("");
  const [answer, setAnswer] = useState<InterrogationAnswer | null>(null);

  const askMutation = useMutation({
    mutationFn: (q: string) => api.interrogateTender({ tenderId, question: q }),
    onSuccess: (res) => setAnswer(res),
  });

  const handleAsk = (e: FormEvent) => {
    e.preventDefault();
    if (question.trim()) askMutation.mutate(question.trim());
  };

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <h2 id={headingId} className="mb-2 font-semibold text-lg">
        {t("operations.qa.title")}
      </h2>
      <p className="mb-3 max-w-prose text-ink-2 text-sm">{t("operations.qa.subtitle")}</p>
      <form onSubmit={handleAsk} className="flex flex-wrap items-end gap-2">
        <label className="flex flex-1 flex-col gap-1 text-xs">
          <span className="font-medium text-ink-2">{t("operations.qa.inputLabel")}</span>
          <input
            type="text"
            value={question}
            onChange={(e) => setQuestion(e.target.value)}
            placeholder={t("operations.qa.placeholder")}
            required
            className="min-h-8 w-full min-w-56 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
          />
        </label>
        <Button type="submit" disabled={askMutation.isPending}>
          <span className="inline-flex items-center gap-1.5">
            <SearchIcon />
            {t("operations.qa.askButton")}
          </span>
        </Button>
      </form>
      {answer && (
        <div className="mt-3 border border-rule bg-paper p-3 text-sm" role="status">
          <div className="flex flex-wrap items-center gap-2">
            <Chip
              look={
                answer.status === "met"
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : answer.status === "partly_met"
                    ? { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
                    : { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" }
              }
            >
              {t(`operations.qa.status.${answer.status}`)}
            </Chip>
            <span className="text-ink-2 text-xs">{t("operations.qa.confidence", { level: answer.confidence })}</span>
            {answer.needs_review && (
              <span className="font-semibold text-mid text-xs">{t("operations.qa.needsReview")}</span>
            )}
          </div>
          <p className="mt-2 text-ink text-xs">
            {answer.clause_ref && answer.page
              ? t("operations.qa.sourceDetail", {
                  clause: answer.clause_ref,
                  page: formatCount(answer.page, lng),
                  evidence: formatCount(answer.evidence_count, lng),
                })
              : t("operations.qa.noSource")}
          </p>
        </div>
      )}
    </section>
  );
}

function IntakeAndDeadlineSection({
  tenderId,
  mainDocId,
  isAuthority,
  lng,
  onUpdated,
  onAnnounce,
}: {
  tenderId: TenderId;
  mainDocId: DocId | null;
  isAuthority: boolean;
  lng: Language;
  onUpdated: () => void;
  onAnnounce: (msg: string) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const headingId = useId();
  const [fileName, setFileName] = useState("Addendum_2.md");
  const [docText, setDocText] = useState("");
  const [isAddendum, setIsAddendum] = useState(false);
  const [lastIngest, setLastIngest] = useState<IngestResult | null>(null);

  const [deadlineIso, setDeadlineIso] = useState("2027-03-18T15:00");
  const [tz, setTz] = useState("Africa/Lagos");
  const [method, setMethod] = useState("Sealed hard copy and e-portal upload");

  const ingestMutation = useMutation({
    mutationFn: () =>
      api.ingestDocumentText({
        tenderId,
        fileName: fileName.trim(),
        amends: isAddendum ? mainDocId : null,
        text: docText,
      }),
    onSuccess: (res) => {
      setLastIngest(res);
      setDocText("");
      onUpdated();
      onAnnounce(
        t("operations.intake.ingestedNotice", {
          added: formatCount(res.requirements_added, lng),
          superseded: formatCount(res.superseded_count, lng),
        }),
      );
    },
    onError: () => onAnnounce(t("operations.intake.failed")),
  });

  const deadlineMutation = useMutation({
    mutationFn: () => {
      const parsed = Date.parse(`${deadlineIso}:00Z`);
      if (Number.isNaN(parsed)) throw new Error("invalid date");
      return api.confirmOrChangeDeadline({
        tenderId,
        deadlineMs: parsed,
        tz: tz.trim(),
        submissionMethod: method.trim(),
      });
    },
    onSuccess: () => {
      onUpdated();
      onAnnounce(t("operations.deadline.updatedNotice"));
    },
    onError: () => onAnnounce(t("operations.deadline.failed")),
  });

  return (
    <section aria-labelledby={headingId} className="grid gap-4 lg:grid-cols-2">
      <div className="border border-rule-strong bg-sheet p-4">
        <h2 id={headingId} className="mb-2 font-semibold text-lg">
          {t("operations.intake.title")}
        </h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (fileName.trim() && docText.trim()) ingestMutation.mutate();
          }}
          className="flex flex-col gap-3"
        >
          <div className="flex flex-wrap items-end gap-3">
            <label className="flex flex-1 flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.intake.fileNameLabel")}</span>
              <input
                type="text"
                value={fileName}
                onChange={(e) => setFileName(e.target.value)}
                required
                className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
            <label className="flex items-center gap-2 text-xs">
              <input type="checkbox" checked={isAddendum} onChange={(e) => setIsAddendum(e.target.checked)} />
              <span>{t("operations.intake.addendumToggle")}</span>
            </label>
          </div>
          <label className="flex flex-col gap-1 text-xs">
            <span className="font-medium text-ink-2">{t("operations.intake.textLabel")}</span>
            <textarea
              rows={3}
              value={docText}
              onChange={(e) => setDocText(e.target.value)}
              placeholder={t("operations.intake.textPlaceholder")}
              required
              className="rounded-sm border border-rule-strong bg-sheet p-2 text-sm"
            />
          </label>
          <div className="flex items-center gap-3">
            <Button type="submit" disabled={ingestMutation.isPending}>
              {t("operations.intake.submitButton")}
            </Button>
            {lastIngest && (
              <span className="text-go text-xs">
                {t("operations.intake.ingestedNotice", {
                  added: formatCount(lastIngest.requirements_added, lng),
                  superseded: formatCount(lastIngest.superseded_count, lng),
                })}
              </span>
            )}
          </div>
        </form>
      </div>

      <div className="border border-rule-strong bg-sheet p-4">
        <h2 className="mb-2 font-semibold text-lg">{t("operations.deadline.title")}</h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            deadlineMutation.mutate();
          }}
          className="flex flex-col gap-3"
        >
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.deadline.instantLabel")}</span>
              <input
                type="datetime-local"
                value={deadlineIso}
                onChange={(e) => setDeadlineIso(e.target.value)}
                disabled={!isAuthority}
                required
                className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.deadline.tzLabel")}</span>
              <input
                type="text"
                value={tz}
                onChange={(e) => setTz(e.target.value)}
                disabled={!isAuthority}
                required
                className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
          </div>
          <label className="flex flex-col gap-1 text-xs">
            <span className="font-medium text-ink-2">{t("operations.deadline.methodLabel")}</span>
            <input
              type="text"
              value={method}
              onChange={(e) => setMethod(e.target.value)}
              disabled={!isAuthority}
              required
              className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
            />
          </label>
          <div>
            <Button type="submit" disabled={!isAuthority || deadlineMutation.isPending}>
              {t("operations.deadline.saveButton")}
            </Button>
          </div>
        </form>
      </div>
    </section>
  );
}

function HeritageFoldersSection({
  overview,
  lng,
  onUpdated,
  onAnnounce,
}: {
  overview: OperationsOverview;
  lng: Language;
  onUpdated: () => void;
  onAnnounce: (msg: string) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const headingId = useId();
  const [folderPath, setFolderPath] = useState("");
  const [allow, setAllow] = useState(true);
  const [lastIndex, setLastIndex] = useState<IndexSummary | null>(null);

  const saveFolder = useMutation({
    mutationFn: () => api.saveHeritageFolder({ folderPath: folderPath.trim(), allow }),
    onSuccess: () => {
      setFolderPath("");
      onUpdated();
      onAnnounce(t("operations.heritage.savedNotice"));
    },
  });

  const runIndex = useMutation({
    mutationFn: () => api.runHeritageIndex(),
    onSuccess: (summary) => {
      setLastIndex(summary);
      onUpdated();
      onAnnounce(
        t("operations.heritage.indexedNotice", {
          indexed: formatCount(summary.files_indexed, lng),
          chunks: formatCount(summary.chunks_written, lng),
        }),
      );
    },
  });

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h2 id={headingId} className="font-semibold text-lg">
          {t("operations.heritage.title")}
        </h2>
        <Button type="button" onClick={() => runIndex.mutate()} disabled={runIndex.isPending}>
          {t("operations.heritage.runButton")}
        </Button>
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (folderPath.trim()) saveFolder.mutate();
        }}
        className="mb-3 flex flex-wrap items-end gap-3"
      >
        <label className="flex flex-1 flex-col gap-1 text-xs">
          <span className="font-medium text-ink-2">{t("operations.heritage.folderLabel")}</span>
          <input
            type="text"
            value={folderPath}
            onChange={(e) => setFolderPath(e.target.value)}
            placeholder={t("operations.heritage.folderPlaceholder")}
            required
            className="min-h-8 min-w-56 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
          />
        </label>
        <label className="flex flex-col gap-1 text-xs">
          <span className="font-medium text-ink-2">{t("operations.heritage.ruleLabel")}</span>
          <select
            value={allow ? "allow" : "exclude"}
            onChange={(e) => setAllow(e.target.value === "allow")}
            className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
          >
            <option value="allow">{t("operations.heritage.ruleAllow")}</option>
            <option value="exclude">{t("operations.heritage.ruleExclude")}</option>
          </select>
        </label>
        <Button type="submit" disabled={saveFolder.isPending}>
          {t("operations.heritage.addButton")}
        </Button>
      </form>
      {lastIndex && (
        <p className="mb-3 text-go text-xs">
          {t("operations.heritage.indexedNotice", {
            indexed: formatCount(lastIndex.files_indexed, lng),
            chunks: formatCount(lastIndex.chunks_written, lng),
          })}
        </p>
      )}
      <ul className="divide-y divide-rule text-sm">
        {overview.heritage_folders.map((folder) => (
          <li key={folder.folder_path} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <span className="font-mono text-xs">{folder.folder_path}</span>
            <span className={folder.rule === "allow" ? "font-semibold text-go text-xs" : "text-ink-2 text-xs"}>
              {folder.rule === "allow" ? t("operations.heritage.ruleAllow") : t("operations.heritage.ruleExclude")}
            </span>
          </li>
        ))}
      </ul>
      {overview.locked_files.length > 0 && (
        <p className="mt-2 text-mid text-xs">
          {t("operations.heritage.lockedFiles", { count: formatCount(overview.locked_files.length, lng) })}
        </p>
      )}
    </section>
  );
}

/** Field operations, governance, intake, Q&A interrogation, security posture, and Success Log screen. */
export function OperationsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const queryClient = useQueryClient();
  const isAuthority = session.role === "authority";

  const alertsHeadingId = useId();
  const successHeadingId = useId();
  const [notice, setNotice] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<TenderOutcome>("withdrawn");
  const [debrief, setDebrief] = useState("");
  const [baselineHours, setBaselineHours] = useState("140");
  const [actualHours, setActualHours] = useState("28");

  const { data: overview } = useSuspenseQuery({
    queryKey: ["operations", tenderId],
    queryFn: () => api.operationsOverview({ tenderId }),
  });

  const { data: readiness } = useSuspenseQuery({
    queryKey: ["readiness-detail", tenderId],
    queryFn: () => api.readinessDetail({ tenderId }),
  });

  const mainDocId = readiness.documents.find((d) => d.kind === "main")?.doc_id ?? null;

  const invalidateAll = () => {
    void queryClient.invalidateQueries({ queryKey: ["operations", tenderId] });
    void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    void queryClient.invalidateQueries({ queryKey: ["readiness-detail", tenderId] });
  };

  const criticalMutation = useMutation({
    mutationFn: (critical: boolean) => api.toggleCriticalFlag({ tenderId, critical }),
    onSuccess: (next) => {
      invalidateAll();
      setNotice(next.critical ? t("operations.criticalOnNotice") : t("operations.criticalOffNotice"));
    },
  });

  const outcomeMutation = useMutation({
    mutationFn: () =>
      api.recordOutcome({
        tenderId,
        outcome,
        debrief,
        baselineHours: Number.parseInt(baselineHours, 10) || 0,
        actualHours: Number.parseInt(actualHours, 10) || 0,
      }),
    onSuccess: () => {
      setDebrief("");
      invalidateAll();
      setNotice(t("operations.successLog.recordedNotice"));
    },
    onError: (err) => {
      if (!(err instanceof CoreRefusal && err.code === "denied")) setNotice(t("operations.successLog.refusedNotice"));
    },
  });

  const exportIcsMutation = useMutation({
    mutationFn: () => api.exportCalendarIcs({ tenderId }),
    onSuccess: (ics) => {
      downloadText(`koteviq-${tenderId.slice(0, 8)}.ics`, "text/calendar;charset=utf-8", ics);
      setNotice(t("operations.icsExported"));
    },
  });

  const exportAuditMutation = useMutation({
    mutationFn: () => api.exportAuditLog(),
    onSuccess: (json) => {
      downloadText("koteviq-signed-audit-log.json", "application/json;charset=utf-8", json);
      setNotice(t("operations.auditExported"));
    },
  });

  return (
    <div className="flex flex-col gap-5">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="font-semibold text-2xl leading-tight">{t("operations.title")}</h1>
          <p className="text-ink-2 text-sm">{overview.tender_title}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {isAuthority && (
            <Button
              type="button"
              aria-pressed={overview.critical}
              onClick={() => criticalMutation.mutate(!overview.critical)}
              disabled={criticalMutation.isPending}
            >
              {overview.critical ? t("operations.criticalActive") : t("operations.criticalInactive")}
            </Button>
          )}
          <Button type="button" onClick={() => exportIcsMutation.mutate()} disabled={exportIcsMutation.isPending}>
            {t("operations.exportIcsButton")}
          </Button>
          <Button type="button" onClick={() => exportAuditMutation.mutate()} disabled={exportAuditMutation.isPending}>
            {t("operations.exportAuditButton")}
          </Button>
        </div>
      </header>

      {notice && (
        <p role="status" className="border border-rule-strong bg-paper px-3 py-2 text-ink text-sm">
          {notice}
        </p>
      )}

      <InterrogationSection tenderId={tenderId} lng={lng} />

      <IntakeAndDeadlineSection
        tenderId={tenderId}
        mainDocId={mainDocId}
        isAuthority={isAuthority}
        lng={lng}
        onUpdated={invalidateAll}
        onAnnounce={setNotice}
      />

      <SecurityPostureSection overview={overview} lng={lng} onLockMutated={invalidateAll} onAnnounce={setNotice} />

      <HeritageFoldersSection overview={overview} lng={lng} onUpdated={invalidateAll} onAnnounce={setNotice} />

      <section aria-labelledby={alertsHeadingId} className="border border-rule-strong bg-sheet p-4">
        <h2 id={alertsHeadingId} className="mb-3 font-semibold text-lg">
          {t("operations.alertsTitle")}
        </h2>
        {overview.in_app_alerts.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("operations.alertsEmpty")}</p>
        ) : (
          <ul className="divide-y divide-rule text-sm">
            {overview.in_app_alerts.map((alert) => (
              <li
                key={`${alert.code}-${alert.created_at}-${alert.summary}`}
                className="flex flex-wrap items-center justify-between gap-2 py-2"
              >
                <div className="flex items-center gap-2">
                  <span className="rounded-sm border border-rule-strong bg-paper px-1.5 py-0.5 font-mono font-semibold text-xs">
                    {alert.code}
                  </span>
                  <span>{alert.summary}</span>
                </div>
                <span className="text-ink-2 text-xs">{formatInstant(alert.created_at, session.time_zone, lng)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section aria-labelledby={successHeadingId} className="border border-rule-strong bg-sheet p-4">
        <h2 id={successHeadingId} className="mb-3 font-semibold text-lg">
          {t("operations.successLog.title")}
        </h2>
        {isAuthority && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              outcomeMutation.mutate();
            }}
            className="mb-4 flex flex-wrap items-end gap-3 border-rule border-b pb-4"
          >
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.successLog.outcomeLabel")}</span>
              <select
                value={outcome}
                onChange={(e) => setOutcome(e.target.value as TenderOutcome)}
                className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              >
                <option value="won">{t("operations.successLog.outcome.won")}</option>
                <option value="lost">{t("operations.successLog.outcome.lost")}</option>
                <option value="withdrawn">{t("operations.successLog.outcome.withdrawn")}</option>
                <option value="no_bid">{t("operations.successLog.outcome.no_bid")}</option>
              </select>
            </label>
            <label className="flex flex-1 flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.successLog.debriefLabel")}</span>
              <input
                type="text"
                value={debrief}
                onChange={(e) => setDebrief(e.target.value)}
                placeholder={t("operations.successLog.debriefPlaceholder")}
                className="min-h-8 min-w-48 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.successLog.baselineLabel")}</span>
              <input
                type="number"
                min={0}
                value={baselineHours}
                onChange={(e) => setBaselineHours(e.target.value)}
                className="min-h-8 w-24 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-medium text-ink-2">{t("operations.successLog.actualLabel")}</span>
              <input
                type="number"
                min={0}
                value={actualHours}
                onChange={(e) => setActualHours(e.target.value)}
                className="min-h-8 w-24 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
              />
            </label>
            <Button type="submit" disabled={outcomeMutation.isPending}>
              {t("operations.successLog.saveButton")}
            </Button>
          </form>
        )}

        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("operations.successLog.colTender")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("operations.successLog.colOutcome")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("operations.successLog.colScore")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("operations.successLog.colSaved")}
                </th>
                <th scope="col" className="py-2 font-medium">
                  {t("operations.successLog.colDebrief")}
                </th>
              </tr>
            </thead>
            <tbody>
              {overview.success_log.map((row) => (
                <tr key={`${row.tender_id}-${row.recorded_at}`} className="border-rule border-b">
                  <th scope="row" className="py-2 pr-3 font-medium">
                    {row.title}
                  </th>
                  <td className="py-2 pr-3">{t(`operations.successLog.outcome.${row.outcome}`)}</td>
                  <td className="py-2 pr-3 text-right">
                    {row.score_bps === null ? "—" : formatPercent(row.score_bps, lng)}
                  </td>
                  <td className="py-2 pr-3 text-right font-semibold text-go">
                    {t("operations.successLog.hoursSaved", { h: formatCount(row.hours_saved, lng) })}
                  </td>
                  <td className="py-2 text-ink-2">{row.debrief || "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
}
