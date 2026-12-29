import { useMutation, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { isDenied } from "../../bindings/api";
import {
  type AuthorityDesk,
  type DocId,
  type HeritageScope,
  type IndexSummary,
  type InterrogationAnswer,
  LossReason,
  type ModeBStatus,
  type OperationsOverview,
  type TenderId,
  type TenderOutcome,
  TzName,
  type UtcMillis,
} from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { download } from "../../shared/download";
import {
  asLanguage,
  formatCount,
  formatInstant,
  formatPercent,
  type Language,
  readWallTime,
  type TypedTime,
  wallTime,
  zoneCity,
} from "../../shared/i18n/format";
import { InAppAlerts } from "../../shared/in-app-alerts";
import { ProvenSetPanel } from "../../shared/proven-set";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { ConfirmButton, ConfirmSubmit } from "../../shared/ui/confirm";
import { CheckboxField, Field, SelectInput, TextInput } from "../../shared/ui/field";
import { AlertIcon, GoIcon, NoGoIcon, SearchIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { MODE_B_LOOK } from "../../shared/ui/OnlineDraftPanel";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { ZoneInput } from "../../shared/ui/zone-input";
import { BidTools } from "./BidTools";
import { KeysAndRecovery } from "./KeysAndRecovery";
import { type ChosenReason, LossReasonField } from "./LossReasonField";
import { OwnOffers } from "./OwnOffers";
import { PastBidSearch } from "./PastBidSearch";
import { RepeatedTime } from "./repeated-time";
import { SectionOwnersPanel } from "./SectionOwnersPanel";
import { TenderFilesPanel } from "./TenderFilesPanel";
import { WinningHistoryPanel } from "./WinningHistoryPanel";

function SecurityPostureSection({
  overview,
  lng,
  onLockMutated,
}: {
  overview: OperationsOverview;
  lng: Language;
  onLockMutated: () => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [passcode, setPasscode] = useState("");
  const [timeoutMin, setTimeoutMin] = useState(String(overview.app_lock.timeout_minutes));
  const [lockNotice, setLockNotice] = useState<string | null>(null);
  const [lockError, setLockError] = useState<string | null>(null);
  const lockErrorId = useId();

  const lockMutation = useMutation({
    mutationFn: (vars: { action: "configure" | "lock"; code: string | null; timeout: number | null }) =>
      api.appLockAction({ action: vars.action, passcode: vars.code, timeoutMinutes: vars.timeout }),
    onSuccess: (status, vars) => {
      setPasscode("");
      setLockError(null);
      if (vars.action === "lock") {
        void queryClient.cancelQueries();
        void navigate({ to: "/locked", replace: true });
        return;
      }
      onLockMutated();
      setLockNotice(t("operations.lock.configuredNotice", { min: formatCount(status.timeout_minutes, lng) }));
    },
    onError: (err) => {
      setLockNotice(null);
      setLockError(t(isDenied(err) ? "error.notStored" : "operations.lock.invalidPasscode"));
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
    <Panel title={t("operations.securityTitle")}>
      <dl className="grid gap-3 md:grid-cols-3">
        <div className="flex flex-col gap-1 border border-rule bg-paper p-3">
          <dt className="font-medium text-ink-2 text-xs">{t("operations.diskEncryptionLabel")}</dt>
          <dd className="flex items-center gap-2">
            <Chip
              wrap
              look={
                overview.disk_encryption.encrypted
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
              }
            >
              {overview.disk_encryption.encrypted ? t("operations.diskEncrypted") : t("operations.diskUnencrypted")}
            </Chip>
          </dd>
          <dd className="font-mono text-ink-2 text-xs">{overview.disk_encryption.method}</dd>
        </div>

        <div className="flex flex-col gap-1 border border-rule bg-paper p-3">
          <dt className="font-medium text-ink-2 text-xs">{t("operations.auditChainLabel")}</dt>
          <dd className="flex items-center gap-2">
            <Chip
              wrap
              look={
                overview.audit_chain_valid
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" }
              }
            >
              {overview.audit_chain_valid ? t("operations.auditValid") : t("operations.auditBroken")}
            </Chip>
          </dd>
          <dd className="text-ink-2 text-xs">
            {t("operations.successLog.auditVerifiedCount", { n: formatCount(overview.audit_records_verified, lng) })} ·{" "}
            {t("operations.externalSends", { n: formatCount(overview.external_send_count, lng) })}
          </dd>
        </div>
      </dl>

      <div className="flex flex-col gap-3 border-rule border-t pt-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold text-sm">{t("operations.lock.title")}</h3>
          <Chip
            wrap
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
          <Field label={t("operations.lock.passcodeLabel")} refusedBy={lockError === null ? undefined : lockErrorId}>
            <TextInput
              type="password"
              autoComplete="new-password"
              value={passcode}
              onChange={(e) => setPasscode(e.target.value)}
              minLength={15}
              maxLength={128}
              required
            />
          </Field>
          <Field label={t("operations.lock.timeoutLabel")}>
            <TextInput
              type="number"
              min={1}
              max={240}
              value={timeoutMin}
              onChange={(e) => setTimeoutMin(e.target.value)}
              className="w-24"
            />
          </Field>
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
        <StatusRegion tone="go" message={lockNotice} />
        <InlineAlert id={lockErrorId} message={lockError} />
      </div>
    </Panel>
  );
}

function ModeBPolicyForm({
  modeB,
  isAuthority,
  onSaved,
}: {
  modeB: ModeBStatus;
  isAuthority: boolean;
  onSaved: (notice: string) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const [modeALock, setModeALock] = useState(modeB.mode_a_lock);
  const [providerName, setProviderName] = useState(modeB.provider_name ?? "");
  const [baseUrl, setBaseUrl] = useState(modeB.base_url ?? "");
  const [model, setModel] = useState(modeB.model ?? "");
  const [apiKey, setApiKey] = useState("");
  const [contractVerified, setContractVerified] = useState(modeB.contract_verified);
  const [error, setError] = useState<string | null>(null);

  const saveMutation = useMutation({
    mutationFn: () =>
      api.configureModeB({
        modeALock,
        providerName: providerName.trim() || null,
        baseUrl: baseUrl.trim() || null,
        model: model.trim() || null,
        apiKey: apiKey.trim() || null,
        contractVerified,
      }),
    onSuccess: () => {
      setApiKey("");
      setError(null);
      onSaved(t("modeB.policySaved"));
    },
    onError: (err) => setError(t(isDenied(err) ? "error.notStored" : "modeB.policyFailed")),
  });

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    saveMutation.mutate();
  };

  return (
    <form onSubmit={handleSubmit} className="flex flex-col gap-3">
      <CheckboxField label={t("modeB.lockLabel")} checked={modeALock} onChange={setModeALock} disabled={!isAuthority} />
      <div className="grid gap-3 md:grid-cols-2">
        <Field label={t("modeB.providerNameLabel")}>
          <TextInput
            type="text"
            maxLength={120}
            value={providerName}
            onChange={(e) => setProviderName(e.target.value)}
            disabled={!isAuthority}
          />
        </Field>
        <Field label={t("modeB.baseUrlLabel")}>
          <TextInput
            type="url"
            maxLength={300}
            value={baseUrl}
            onChange={(e) => setBaseUrl(e.target.value)}
            placeholder="https://api.provider.example/v1"
            disabled={!isAuthority}
          />
        </Field>
        <Field label={t("modeB.modelLabel")}>
          <TextInput
            type="text"
            maxLength={120}
            value={model}
            onChange={(e) => setModel(e.target.value)}
            disabled={!isAuthority}
          />
        </Field>
        <Field label={t("modeB.apiKeyLabel")}>
          <TextInput
            type="password"
            autoComplete="off"
            maxLength={300}
            value={apiKey}
            onChange={(e) => setApiKey(e.target.value)}
            placeholder={modeB.has_api_key ? t("modeB.apiKeyPlaceholderSet") : t("modeB.apiKeyPlaceholderUnset")}
            disabled={!isAuthority}
          />
        </Field>
      </div>
      <CheckboxField
        label={t("modeB.contractVerifiedLabel")}
        checked={contractVerified}
        onChange={setContractVerified}
        disabled={!isAuthority}
      />
      <div>
        <Button type="submit" disabled={!isAuthority || saveMutation.isPending}>
          {t("modeB.savePolicyButton")}
        </Button>
      </div>
      <InlineAlert message={error} />
    </form>
  );
}

function ModeBPolicySection({
  modeB,
  isAuthority,
  onUpdated,
}: {
  modeB: ModeBStatus;
  isAuthority: boolean;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const [notice, setNotice] = useState<string | null>(null);
  const { readiness } = modeB;
  if (readiness === "not_in_this_build") return null;
  const formKey = [
    modeB.mode_a_lock,
    modeB.provider_name ?? "",
    modeB.base_url ?? "",
    modeB.model ?? "",
    modeB.contract_verified,
    modeB.has_api_key,
  ].join("|");

  return (
    <Panel
      title={t("modeB.policyTitle")}
      subtitle={t("modeB.policySubtitle")}
      headerAction={
        <Chip wrap look={MODE_B_LOOK[readiness]}>
          {t(`modeB.status.${readiness}`)}
        </Chip>
      }
    >
      <ModeBPolicyForm
        key={formKey}
        modeB={modeB}
        isAuthority={isAuthority}
        onSaved={(msg) => {
          setNotice(msg);
          onUpdated();
        }}
      />
      <StatusRegion tone="go" message={notice} />
    </Panel>
  );
}

function InterrogationSection({ tenderId, lng }: { tenderId: TenderId; lng: Language }) {
  const { t } = useTranslation();
  const api = useApi();
  const [question, setQuestion] = useState("");
  const [answer, setAnswer] = useState<InterrogationAnswer | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const askMutation = useMutation({
    mutationFn: (q: string) => api.interrogateTender({ tenderId, question: q }),
    // An old answer left under a new question would read as its answer.
    onMutate: () => {
      setAnswer(null);
      setErrorMsg(null);
    },
    onSuccess: (res) => setAnswer(res),
    onError: () => setErrorMsg(t("operations.qa.failed")),
  });

  const handleAsk = (e: FormEvent) => {
    e.preventDefault();
    if (question.trim()) askMutation.mutate(question.trim());
  };

  return (
    <Panel title={t("operations.qa.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("operations.qa.subtitle")}</p>
      <form onSubmit={handleAsk} className="flex flex-wrap items-end gap-3">
        <Field label={t("operations.qa.inputLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            type="text"
            value={question}
            onChange={(e) => setQuestion(e.target.value)}
            placeholder={t("operations.qa.placeholder")}
            required
            className="w-full"
          />
        </Field>
        <Button type="submit" disabled={askMutation.isPending}>
          <SearchIcon />
          {t("operations.qa.askButton")}
        </Button>
      </form>
      <div role="status" aria-live="polite">
        {answer && (
          <div className="flex flex-col gap-2 border border-rule bg-paper p-3 text-sm">
            <div className="flex flex-wrap items-center gap-2">
              <Chip
                wrap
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
              <span className="text-ink-2 text-xs">
                {t("operations.qa.confidence", { level: t(`operations.qa.level.${answer.confidence}`) })}
              </span>
              {answer.needs_review && (
                <span className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
                  <AlertIcon />
                  {t("operations.qa.needsReview")}
                </span>
              )}
            </div>
            <p className="text-ink text-xs">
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
      </div>
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}

type ConfirmedDeadline = NonNullable<AuthorityDesk["tender"]["confirmed"]>;

/** The typed deadline as the tender's zone and this PC's zone show it, to check before it is saved (WCAG 3.3.4). */
function DeadlineReadback({
  at,
  zone,
  repeated,
  lng,
}: {
  at: UtcMillis;
  zone: TzName;
  repeated: boolean;
  lng: Language;
}) {
  const { t } = useTranslation();
  const userZone = useSession().time_zone;
  return (
    <div className="flex flex-col gap-0.5 border border-rule bg-paper px-3 py-2 text-sm">
      <p className="font-semibold">
        {t("countdown.tender", { time: formatInstant(at, zone, lng), city: zoneCity(zone, lng) })}
      </p>
      <p className="text-ink-2">
        {t("countdown.yours", { time: formatInstant(at, userZone, lng), city: zoneCity(userZone, lng) })}
      </p>
      {repeated && <RepeatedTime />}
    </div>
  );
}

/**
 * Confirms or moves the submission deadline. The time is typed as the tender's own clock shows it,
 * the way the tender document prints it, and is read back in both zones before anything is saved.
 */
function DeadlineForm({
  tenderId,
  confirmed,
  isAuthority,
  lng,
  onSaved,
}: {
  tenderId: TenderId;
  confirmed: ConfirmedDeadline | null;
  isAuthority: boolean;
  lng: Language;
  onSaved: () => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const api = useApi();
  // Until someone types, the form shows what is confirmed, so a change that arrives by sync shows too.
  const [draft, setDraft] = useState<{ local: string; tz: string; method: string } | null>(null);
  const [outcome, setOutcome] = useState<"saved" | "refused" | null>(null);
  const { local, tz, method } = draft ?? {
    local: confirmed ? wallTime(confirmed.deadline.at, confirmed.deadline.tz) : "",
    tz: confirmed?.deadline.tz ?? "",
    method: confirmed?.submission_method ?? "",
  };
  const edit = (change: Partial<{ local: string; tz: string; method: string }>) => {
    setOutcome(null);
    setDraft({ local, tz, method, ...change });
  };
  const zone = TzName.safeParse(tz.trim());
  const typed: TypedTime = zone.success ? readWallTime(local, zone.data) : { kind: "unreadable" };
  const at = "at" in typed ? typed.at : null;

  const unchanged = confirmed !== null && at === confirmed.deadline.at && tz.trim() === confirmed.deadline.tz;

  const save = useMutation({
    // What was on show when the button was pressed, whatever is typed before the core answers.
    mutationFn: (sent: { draft: typeof draft; at: UtcMillis; tz: string; method: string }) =>
      api.confirmOrChangeDeadline({ tenderId, deadlineMs: sent.at, tz: sent.tz, submissionMethod: sent.method }),
    onMutate: () => setOutcome(null),
    onSuccess: async (_reply, sent) => {
      setOutcome("saved");
      // The draft stays on show until the confirmed deadline has been read again, and a correction
      // typed in the meantime stays after it.
      await onSaved();
      setDraft((current) => (current === sent.draft ? null : current));
    },
    onError: () => setOutcome("refused"),
  });

  const whyId = useId();
  const whyClosed = () => {
    if (!isAuthority) return t("operations.deadline.authorityOnly");
    return unchanged && outcome === null ? t("operations.deadline.unchanged") : null;
  };
  const problem = () => {
    if (tz.trim() !== "" && !zone.success) return t("operations.deadline.unknownZone");
    if (typed.kind === "skipped" && zone.success)
      return t("operations.deadline.skippedTime", { city: zoneCity(zone.data, lng) });
    return outcome === "refused" ? t("operations.deadline.failed") : null;
  };

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (at !== null && !unchanged) save.mutate({ draft, at, tz: tz.trim(), method: method.trim() });
      }}
      className="flex flex-col gap-3"
    >
      <div className="grid items-end gap-3 sm:grid-cols-2">
        <Field label={t("operations.deadline.instantLabel")} hint={t("operations.deadline.instantHint")}>
          <TextInput
            type="datetime-local"
            value={local}
            onChange={(e) => edit({ local: e.target.value })}
            disabled={!isAuthority}
            required
          />
        </Field>
        <Field label={t("operations.deadline.tzLabel")} hint={t("operations.deadline.tzHint")}>
          <ZoneInput value={tz} onChange={(e) => edit({ tz: e.target.value })} disabled={!isAuthority} required />
        </Field>
      </div>
      <Field
        label={t("operations.deadline.methodLabel")}
        hint={confirmed ? t("operations.deadline.methodFixed") : undefined}
      >
        <TextInput
          type="text"
          value={method}
          onChange={(e) => edit({ method: e.target.value })}
          readOnly={confirmed !== null}
          disabled={!isAuthority}
          required
        />
      </Field>
      {at !== null && zone.success && (
        <DeadlineReadback at={at} zone={zone.data} repeated={typed.kind === "twice"} lng={lng} />
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button
          type="submit"
          aria-describedby={whyId}
          disabled={!isAuthority || at === null || unchanged || save.isPending}
        >
          {confirmed ? t("operations.deadline.saveButton") : t("operations.deadline.confirmButton")}
        </Button>
        <p id={whyId} className="max-w-[var(--prose-measure)] text-ink-2 text-xs">
          {whyClosed()}
        </p>
      </div>
      <InlineAlert message={problem()} />
      <StatusRegion tone="go" message={outcome === "saved" ? t("operations.deadline.updatedNotice") : null} />
    </form>
  );
}

function IntakeAndDeadlineSection({
  tenderId,
  mainDocId,
  confirmed,
  isAuthority,
  lng,
  onUpdated,
}: {
  tenderId: TenderId;
  mainDocId: DocId | null;
  confirmed: ConfirmedDeadline | null;
  isAuthority: boolean;
  lng: Language;
  onUpdated: () => Promise<unknown>;
}) {
  const { t } = useTranslation();
  return (
    <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-2">
      <TenderFilesPanel tenderId={tenderId} mainDocId={mainDocId} lng={lng} onUpdated={onUpdated} />

      <Panel title={t("operations.deadline.title")}>
        <DeadlineForm
          tenderId={tenderId}
          confirmed={confirmed}
          isAuthority={isAuthority}
          lng={lng}
          onSaved={onUpdated}
        />
      </Panel>
    </div>
  );
}

function HeritageFoldersSection({
  overview,
  lng,
  onUpdated,
}: {
  overview: OperationsOverview;
  lng: Language;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const rowId = useId();
  const list = useRef<HTMLUListElement>(null);
  const [allow, setAllow] = useState(true);
  const [lastIndex, setLastIndex] = useState<IndexSummary | null>(null);
  const [folderNotice, setFolderNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const fail = () => {
    setLastIndex(null);
    setFolderNotice(null);
    setErrorMsg(t("operations.heritage.failed"));
  };

  const saveFolder = useMutation({
    mutationFn: () => api.saveHeritageFolder({ allow }),
    onSuccess: (scopes) => {
      if (scopes === null) return;
      setErrorMsg(null);
      setLastIndex(null);
      onUpdated();
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
      setFolderNotice(t("operations.heritage.savedNotice"));
    },
    onError: fail,
  });

  const removeFolder = useMutation({
    mutationFn: (scope: HeritageScope) => api.removeHeritageFolder({ scopeId: scope.scope_id }),
    onSuccess: (scopes, scope) => {
      setErrorMsg(null);
      // The person said no in the dialog of the desktop app, so the folder is still left out.
      if (scopes.some((kept) => kept.scope_id === scope.scope_id)) return;
      setLastIndex(null);
      onUpdated();
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
      setFolderNotice(t("operations.heritage.removedNotice", { folder: scope.display_name }));
    },
    onError: fail,
  });

  const runIndex = useMutation({
    mutationFn: () => api.runHeritageIndex(),
    onSuccess: (summary) => {
      setErrorMsg(null);
      setLastIndex(summary);
      onUpdated();
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
    },
    onError: fail,
  });

  return (
    <Panel
      title={t("operations.heritage.title")}
      headerAction={
        <Button type="button" onClick={() => runIndex.mutate()} disabled={runIndex.isPending}>
          {t("operations.heritage.runButton")}
        </Button>
      }
    >
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("operations.heritage.body")}</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          saveFolder.mutate();
        }}
        className="flex flex-wrap items-end gap-3"
      >
        <Field label={t("operations.heritage.ruleLabel")}>
          <SelectInput value={allow ? "allow" : "exclude"} onChange={(e) => setAllow(e.target.value === "allow")}>
            <option value="allow">{t("operations.heritage.ruleAllow")}</option>
            <option value="exclude">{t("operations.heritage.ruleExclude")}</option>
          </SelectInput>
        </Field>
        <Button type="submit" disabled={saveFolder.isPending}>
          {t("operations.heritage.addButton")}
        </Button>
      </form>
      <StatusRegion
        tone={lastIndex && lastIndex.files_failed > 0 ? "neutral" : "go"}
        message={
          lastIndex
            ? lastIndex.files_failed > 0
              ? t("operations.heritage.indexedWithFailures", {
                  indexed: formatCount(lastIndex.files_indexed, lng),
                  chunks: formatCount(lastIndex.chunks_written, lng),
                  failed: formatCount(lastIndex.files_failed, lng),
                })
              : t("operations.heritage.indexedNotice", {
                  indexed: formatCount(lastIndex.files_indexed, lng),
                  chunks: formatCount(lastIndex.chunks_written, lng),
                })
            : folderNotice
        }
      />
      <InlineAlert message={errorMsg} />
      <ul ref={list} aria-label={t("operations.heritage.title")} className="text-sm">
        {overview.heritage_scopes.map((scope) => (
          <li
            key={scope.scope_id}
            className="flex flex-wrap items-center justify-between gap-2 border-rule border-b py-2.5 last:border-b-0"
          >
            <span id={`${rowId}-${scope.scope_id}`} className="mr-auto font-mono text-xs">
              {scope.display_name}
            </span>
            <Chip
              look={
                scope.rule === "allow"
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" }
              }
            >
              {scope.rule === "allow" ? t("operations.heritage.searched") : t("operations.heritage.leftOut")}
            </Chip>
            <ConfirmButton
              describedBy={`${rowId}-${scope.scope_id}`}
              disabled={removeFolder.isPending}
              title={t("operations.heritage.removeTitle", { folder: scope.display_name })}
              body={t(
                scope.rule === "allow" ? "operations.heritage.removeSearched" : "operations.heritage.removeLeftOut",
              )}
              confirmLabel={t("operations.heritage.removeButton")}
              landing={list}
              onConfirm={() => removeFolder.mutate(scope)}
            >
              {t("operations.heritage.removeButton")}
            </ConfirmButton>
          </li>
        ))}
      </ul>
      {overview.locked_files.length > 0 && (
        <p className="inline-flex items-center gap-1.5 font-medium text-mid text-xs">
          <AlertIcon />
          <span>{t("operations.heritage.lockedFiles", { count: formatCount(overview.locked_files.length, lng) })}</span>
        </p>
      )}
    </Panel>
  );
}

/** One tender's day-to-day settings first, the rare and irreversible acts on its keys last. */
export function OperationsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const queryClient = useQueryClient();
  const isAuthority = session.role === "authority";

  const [headerNotice, setHeaderNotice] = useState<string | null>(null);
  const [headerError, setHeaderError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<TenderOutcome>("withdrawn");
  const [debrief, setDebrief] = useState("");
  const [baselineHours, setBaselineHours] = useState("");
  const [actualHours, setActualHours] = useState("");
  const [contractValueBand, setContractValueBand] = useState("");
  const [currency, setCurrency] = useState("");
  const [lostBecause, setLostBecause] = useState<ChosenReason>("");
  const [outcomeNotice, setOutcomeNotice] = useState<string | null>(null);
  const [outcomeError, setOutcomeError] = useState<string | null>(null);
  const [closing, setClosing] = useState<{ base: number; actual: number } | null>(null);

  const parseWholeHours = (raw: string): number | null => {
    const trimmed = raw.trim();
    if (!/^\d+$/.test(trimmed)) return null;
    const n = Number.parseInt(trimmed, 10);
    return Number.isSafeInteger(n) && n >= 0 && n <= 100_000 ? n : null;
  };

  const [{ data: overview }, { data: readiness }, { data: modeB }, { data: desk }] = useSuspenseQueries({
    queries: [
      { queryKey: ["operations", tenderId], queryFn: () => api.operationsOverview({ tenderId }) },
      { queryKey: ["readiness-detail", tenderId], queryFn: () => api.readinessDetail({ tenderId }) },
      { queryKey: ["mode-b-status"], queryFn: () => api.modeBStatus() },
      { queryKey: ["desk", tenderId], queryFn: () => api.authorityDesk({ tenderId }) },
    ],
  });

  const mainDocId = readiness.documents.find((d) => d.kind === "main")?.doc_id ?? null;

  const invalidateAll = () =>
    Promise.all(
      [
        ["operations", tenderId],
        ["desk", tenderId],
        ["readiness-detail", tenderId],
        ["mode-b-status"],
        ["workpacks"],
        ["winning-history", tenderId],
      ].map((queryKey) => queryClient.invalidateQueries({ queryKey })),
    );
  const headerFailed = () => {
    setHeaderNotice(null);
    setHeaderError(t("operations.headerFailed"));
  };
  const headerDone = (notice: string) => {
    setHeaderError(null);
    setHeaderNotice(notice);
  };

  const criticalMutation = useMutation({
    mutationFn: (critical: boolean) => api.toggleCriticalFlag({ tenderId, critical }),
    onSuccess: (next) => {
      void invalidateAll();
      headerDone(next.critical ? t("operations.criticalOnNotice") : t("operations.criticalOffNotice"));
    },
    onError: headerFailed,
  });

  const outcomeMutation = useMutation({
    mutationFn: ({ base, actual }: { base: number; actual: number }) =>
      api.recordOutcome({
        tenderId,
        outcome,
        debrief,
        baselineHours: base,
        actualHours: actual,
        contractValueBand: contractValueBand.trim() || null,
        currency: currency.trim() || null,
        lostBecause: outcome === "won" ? null : lostBecause || null,
      }),
    onSuccess: () => {
      setOutcomeError(null);
      setDebrief("");
      setContractValueBand("");
      setCurrency("");
      setLostBecause("");
      setBaselineHours("");
      setActualHours("");
      void invalidateAll();
      setOutcomeNotice(t("operations.successLog.recordedNotice"));
    },
    onError: (err) => {
      setOutcomeNotice(null);
      setOutcomeError(t(isDenied(err) ? "error.notStored" : "operations.successLog.refusedNotice"));
    },
  });

  const exportIcsMutation = useMutation({
    mutationFn: () => api.exportCalendarIcs({ tenderId }),
    onSuccess: (ics) => {
      download(`koteviq-${tenderId.slice(0, 8)}.ics`, "text/calendar;charset=utf-8", ics);
      headerDone(t("operations.icsExported"));
    },
    onError: headerFailed,
  });

  const exportAuditMutation = useMutation({
    mutationFn: () => api.exportAuditLog(),
    onSuccess: (json) => {
      download("koteviq-signed-audit-log.json", "application/json;charset=utf-8", json);
      headerDone(t("operations.auditExported"));
    },
    onError: headerFailed,
  });

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-baseline justify-between gap-3">
        <div className="flex flex-col gap-1">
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

      <StatusRegion message={headerNotice} />
      <InlineAlert message={headerError} />

      <IntakeAndDeadlineSection
        tenderId={tenderId}
        mainDocId={mainDocId}
        confirmed={desk.tender.confirmed}
        isAuthority={isAuthority}
        lng={lng}
        onUpdated={invalidateAll}
      />

      <InterrogationSection tenderId={tenderId} lng={lng} />

      <SectionOwnersPanel tenderId={tenderId} />

      <Panel title={t("operations.alertsTitle")}>
        {overview.in_app_alerts.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("operations.alertsEmpty")}</p>
        ) : (
          <InAppAlerts alerts={overview.in_app_alerts} lng={lng} />
        )}
      </Panel>

      <PastBidSearch tenderId={tenderId} />

      {session.role === "bid_manager" && <OwnOffers tenderId={tenderId} />}

      <HeritageFoldersSection overview={overview} lng={lng} onUpdated={invalidateAll} />

      <BidTools tenderId={tenderId} />

      <ProvenSetPanel />

      <SecurityPostureSection overview={overview} lng={lng} onLockMutated={invalidateAll} />

      <ModeBPolicySection modeB={modeB} isAuthority={isAuthority} onUpdated={invalidateAll} />

      <Panel title={t("operations.successLog.title")}>
        <RetentionNote retention={overview.retention} lng={lng} />
        {isAuthority && overview.retention.ends_at === null && (
          <form
            noValidate
            onSubmit={(e) => {
              e.preventDefault();
              const base = parseWholeHours(baselineHours);
              const actual = parseWholeHours(actualHours);
              if (base === null || actual === null) {
                setOutcomeNotice(null);
                setOutcomeError(t("operations.successLog.invalidHours"));
                return;
              }
              setOutcomeError(null);
              setClosing({ base, actual });
            }}
            className="flex flex-col gap-3 border-rule border-b pb-4"
          >
            <div className="flex flex-wrap items-end gap-3">
              <Field label={t("operations.successLog.outcomeLabel")}>
                <SelectInput value={outcome} onChange={(e) => setOutcome(e.target.value as TenderOutcome)}>
                  <option value="won">{t("operations.successLog.outcome.won")}</option>
                  <option value="lost">{t("operations.successLog.outcome.lost")}</option>
                  <option value="withdrawn">{t("operations.successLog.outcome.withdrawn")}</option>
                  <option value="no_bid">{t("operations.successLog.outcome.no_bid")}</option>
                </SelectInput>
              </Field>
              <Field label={t("operations.successLog.debriefLabel")} className="min-w-[min(100%,13rem)] flex-1">
                <TextInput
                  type="text"
                  maxLength={200}
                  value={debrief}
                  onChange={(e) => setDebrief(e.target.value)}
                  placeholder={t("operations.successLog.debriefPlaceholder")}
                  className="w-full"
                />
              </Field>
              <Field label={t("operations.successLog.baselineLabel")}>
                <TextInput
                  type="number"
                  min={0}
                  step={1}
                  required
                  value={baselineHours}
                  onChange={(e) => setBaselineHours(e.target.value)}
                  className="w-24"
                />
              </Field>
              <Field label={t("operations.successLog.actualLabel")}>
                <TextInput
                  type="number"
                  min={0}
                  step={1}
                  required
                  value={actualHours}
                  onChange={(e) => setActualHours(e.target.value)}
                  className="w-24"
                />
              </Field>
              <ConfirmSubmit
                open={closing !== null}
                onClose={() => setClosing(null)}
                title={t("operations.successLog.confirmTitle", { tender: overview.tender_title })}
                body={t(
                  overview.retention.by_itself
                    ? "operations.successLog.confirmBody"
                    : "operations.successLog.confirmBodyByShares",
                  {
                    outcome: t(`operations.successLog.outcome.${outcome}`),
                    days: formatCount(overview.retention.days, lng),
                  },
                )}
                confirmLabel={t("operations.successLog.saveButton")}
                onConfirm={() => closing && outcomeMutation.mutate(closing)}
                disabled={outcomeMutation.isPending}
              >
                {t("operations.successLog.saveButton")}
              </ConfirmSubmit>
            </div>
            <div className="grid gap-3 sm:grid-cols-3">
              <Field label={t("operations.successLog.valueBandLabel")}>
                <TextInput
                  type="text"
                  maxLength={60}
                  value={contractValueBand}
                  onChange={(e) => setContractValueBand(e.target.value)}
                  placeholder="$25M-$50M"
                />
              </Field>
              <Field label={t("operations.successLog.currencyLabel")}>
                <TextInput
                  type="text"
                  maxLength={12}
                  value={currency}
                  onChange={(e) => setCurrency(e.target.value)}
                  placeholder="USD"
                />
              </Field>
              {outcome !== "won" && (
                <LossReasonField
                  label={t("operations.successLog.lossReasonLabel")}
                  value={lostBecause}
                  onChange={setLostBecause}
                />
              )}
            </div>
            <InlineAlert message={outcomeError} />
          </form>
        )}
        <StatusRegion tone="go" message={outcomeNotice} />

        {overview.success_log.length === 0 ? (
          <p className="text-sm">{t("operations.successLog.empty")}</p>
        ) : (
          <DataTable caption={t("operations.successLog.title")}>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("operations.successLog.colTender")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("operations.successLog.colOutcome")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("operations.successLog.colScore")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("operations.successLog.colSaved")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("operations.successLog.colDebrief")}
                </th>
              </tr>
            </thead>
            <tbody>
              {overview.success_log.map((row) => (
                <SuccessLogRow key={`${row.tender_id}-${row.recorded_at}`} row={row} lng={lng} />
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>

      <WinningHistoryPanel tenderId={tenderId} archive={overview.success_log} />

      <KeysAndRecovery tenderId={tenderId} tender={desk.tender} onUpdated={invalidateAll} />
    </div>
  );
}

/** When a closed tender is deleted, and who deletes it. Nothing while the tender is open. */
function RetentionNote({ retention, lng }: { retention: OperationsOverview["retention"]; lng: Language }) {
  const { t } = useTranslation();
  const userZone = useSession().time_zone;
  const note = useRef<HTMLParagraphElement>(null);
  const wasOpen = useRef(retention.ends_at === null);
  useEffect(() => {
    if (retention.ends_at === null) return;
    // Closing the tender removes the form, and the focus with it.
    if (wasOpen.current && document.activeElement === document.body) note.current?.focus();
    wasOpen.current = false;
  }, [retention.ends_at]);
  if (retention.ends_at === null) return null;
  return (
    <p ref={note} tabIndex={-1} className="max-w-[var(--prose-measure)] text-sm focus:outline-none">
      {t(retention.by_itself ? "operations.successLog.deletedByItself" : "operations.successLog.deletedByShares", {
        date: formatInstant(retention.ends_at, userZone, lng),
      })}
    </p>
  );
}

type LogRow = OperationsOverview["success_log"][number];

function HoursCell({ row, lng }: { row: LogRow; lng: Language }) {
  const { t } = useTranslation();
  const hours = row.hours_delta;
  const h = formatCount(Math.abs(hours), lng);
  if (hours === 0) {
    // Nobody typed hours for a tender that came from another PC or from before the app was in use.
    return (
      <td className={`${TD_CLASS} text-right`}>
        {row.baseline_hours > 0 ? t("operations.successLog.hoursZero") : "—"}
      </td>
    );
  }
  return (
    <td className={`${TD_CLASS} text-right font-semibold ${hours > 0 ? "text-go" : "text-nogo"}`}>
      <span className="inline-flex items-center justify-end gap-1">
        {hours > 0 ? <GoIcon /> : <NoGoIcon />}
        {t(hours > 0 ? "operations.successLog.hoursSaved" : "operations.successLog.hoursOverrun", { h })}
      </span>
    </td>
  );
}

function SuccessLogRow({ row, lng }: { row: LogRow; lng: Language }) {
  const { t } = useTranslation();
  // Words from before there was a list stand as they were typed.
  const listed = LossReason.safeParse(row.loss_reason_code);
  const reason = listed.success ? t(`learning.reason.${listed.data}`) : row.loss_reason_code;
  const metaParts = [row.contract_value_band, row.currency, reason].filter(Boolean);

  return (
    <tr className="border-rule border-b align-top">
      <th scope="row" className={ROW_TH_CLASS}>
        {row.title}
      </th>
      <td className={TD_CLASS}>{t(`operations.successLog.outcome.${row.outcome}`)}</td>
      <td className={`${TD_CLASS} text-right`}>{row.score_bps === null ? "—" : formatPercent(row.score_bps, lng)}</td>
      <HoursCell row={row} lng={lng} />
      <td className={`${TD_CLASS} text-ink-2`}>
        <span>{row.debrief || "—"}</span>
        {metaParts.length > 0 && <span className="block font-mono text-xs">{metaParts.join(" · ")}</span>}
      </td>
    </tr>
  );
}
