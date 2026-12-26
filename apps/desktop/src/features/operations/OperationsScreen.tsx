import { useMutation, useQuery, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import {
  type AuthorityDesk,
  CodeSymbols,
  type DirectoryView,
  type DocId,
  type IndexSummary,
  type IngestResult,
  type InterrogationAnswer,
  type KeyRing,
  type LayoutCheck,
  type Learning,
  type LibraryInstall,
  type MailHit,
  type ModeBStatus,
  type OperationsOverview,
  type ProvenSet,
  TenderId,
  type TenderOutcome,
  TzName,
  type UtcMillis,
  type WinDraft,
  type WorkpacksOverview,
} from "../../bindings/schema";
import { copyText } from "../../shared/clipboard";
import { useApi, useSession } from "../../shared/core";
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
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { ConfirmButton, ConfirmSubmit } from "../../shared/ui/confirm";
import { CheckboxField, CodeInput, Field, FileInput, SelectInput, TextInput } from "../../shared/ui/field";
import { AlertIcon, GoIcon, NoGoIcon, SearchIcon } from "../../shared/ui/icons";
import { InlineAlert, PanelFeedback, StatusRegion } from "../../shared/ui/notice";
import { MODE_B_LOOK } from "../../shared/ui/OnlineDraftPanel";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { ZoneInput } from "../../shared/ui/zone-input";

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
      if (!(err instanceof CoreRefusal && err.code === "denied")) setLockError(t("operations.lock.invalidPasscode"));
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

        <div className="flex flex-col gap-1 border border-rule bg-paper p-3">
          <dt className="font-medium text-ink-2 text-xs">{t("operations.challengeLabel")}</dt>
          <dd className="break-all font-mono text-ink text-xs">{overview.activation_challenge}</dd>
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
    onError: (err) => {
      if (!(err instanceof CoreRefusal && err.code === "denied")) {
        setError(t("modeB.policyFailed"));
      }
    },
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
        <Chip wrap look={MODE_B_LOOK[modeB.readiness]}>
          {t(`modeB.status.${modeB.readiness}`)}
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

function RepeatedTime() {
  const { t } = useTranslation();
  return (
    <p className="inline-flex items-center gap-1.5 font-semibold text-mid">
      <AlertIcon />
      {t("operations.deadline.repeatedTime")}
    </p>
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
      <div>
        <Button type="submit" disabled={!isAuthority || at === null || unchanged || save.isPending}>
          {confirmed ? t("operations.deadline.saveButton") : t("operations.deadline.confirmButton")}
        </Button>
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
  const api = useApi();
  const [isAddendum, setIsAddendum] = useState(false);
  const [lastIngest, setLastIngest] = useState<IngestResult | null>(null);
  const [ingestError, setIngestError] = useState<string | null>(null);

  const ingestMutation = useMutation({
    mutationFn: () =>
      api.ingestTenderFile({
        tenderId,
        amends: isAddendum ? mainDocId : null,
      }),
    onSuccess: (res) => {
      setIngestError(null);
      setLastIngest(res);
      if (res) void onUpdated();
    },
    onError: () => {
      setLastIngest(null);
      setIngestError(t("operations.intake.failed"));
    },
  });

  return (
    <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-2">
      <Panel title={t("operations.intake.title")}>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            ingestMutation.mutate();
          }}
          className="flex flex-col gap-3"
        >
          <CheckboxField label={t("operations.intake.addendumToggle")} checked={isAddendum} onChange={setIsAddendum} />
          <div>
            <Button type="submit" disabled={ingestMutation.isPending}>
              {t("operations.intake.submitButton")}
            </Button>
          </div>
          <StatusRegion
            tone="go"
            message={
              lastIngest
                ? t("operations.intake.ingestedNotice", {
                    added: formatCount(lastIngest.requirements_added, lng),
                    fileName: lastIngest.file_name,
                    superseded: formatCount(lastIngest.superseded_count, lng),
                  })
                : null
            }
          />
          <InlineAlert message={ingestError} />
        </form>
      </Panel>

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
      setFolderNotice(t("operations.heritage.savedNotice"));
    },
    onError: fail,
  });

  const runIndex = useMutation({
    mutationFn: () => api.runHeritageIndex(),
    onSuccess: (summary) => {
      setErrorMsg(null);
      setLastIndex(summary);
      onUpdated();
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
      <ul className="text-sm">
        {overview.heritage_scopes.map((scope) => (
          <li
            key={scope.scope_id}
            className="flex flex-wrap items-center justify-between gap-2 border-rule border-b py-2.5 last:border-b-0"
          >
            <span className="font-mono text-xs">{scope.display_name}</span>
            <Chip
              look={
                scope.rule === "allow"
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" }
              }
            >
              {scope.rule === "allow" ? t("operations.heritage.ruleAllow") : t("operations.heritage.ruleExclude")}
            </Chip>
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

function GapsSection({ tenderId, isAuthority, lng }: { tenderId: TenderId; isAuthority: boolean; lng: Language }) {
  const { t } = useTranslation();
  const api = useApi();
  const [visible, setVisible] = useState(true);
  const [draft, setDraft] = useState<WinDraft | null>(null);
  const [layout, setLayout] = useState<LayoutCheck | null>(null);
  const [library, setLibrary] = useState<LibraryInstall | null>(null);
  const [licenceNotice, setLicenceNotice] = useState<string | null>(null);
  const [mailQuery, setMailQuery] = useState("");
  const [mailHits, setMailHits] = useState<MailHit[] | null>(null);
  const [learned, setLearned] = useState<Learning | null>(null);
  const [provenFile, setProvenFile] = useState("");
  const [provenNote, setProvenNote] = useState("");
  const [proven, setProven] = useState<ProvenSet | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const fail = () => setErrorMsg(t("operations.gaps.failed"));

  return (
    <Panel title={t("operations.gaps.title")}>
      <div className="flex flex-col gap-3">
        {isAuthority && (
          <Button
            type="button"
            onClick={() => {
              void api
                .setWithAuthorityVisible({ visible: !visible })
                .then((status) => {
                  setErrorMsg(null);
                  setVisible(status.visible);
                })
                .catch(fail);
            }}
          >
            {visible ? t("operations.gaps.statusHide") : t("operations.gaps.statusShow")}
          </Button>
        )}
        <p className="text-ink-2 text-sm">{visible ? t("operations.gaps.statusOn") : t("operations.gaps.statusOff")}</p>
        {isAuthority && (
          <Button
            type="button"
            onClick={() => {
              void api
                .draftWinThemes({ tenderId })
                .then((next) => {
                  setErrorMsg(null);
                  setDraft(next);
                })
                .catch(fail);
            }}
          >
            {t("operations.gaps.draftButton")}
          </Button>
        )}
        {draft && <p className="text-sm">{draft.summary}</p>}
        {isAuthority && (
          <Button
            type="button"
            onClick={() => {
              void api
                .layoutCheck({ tenderId })
                .then((next) => {
                  setErrorMsg(null);
                  setLayout(next);
                })
                .catch(fail);
            }}
          >
            {t("operations.gaps.layoutButton")}
          </Button>
        )}
        {layout?.findings.map((finding) => (
          <p key={`${finding.rule}-${finding.detail}`} className="text-sm">
            {finding.rule}: {finding.detail}
          </p>
        ))}
        {isAuthority && (
          <Button
            type="button"
            onClick={() => {
              void api
                .installLibraryFile()
                .then((next) => {
                  setErrorMsg(null);
                  if (next) setLibrary(next);
                })
                .catch(fail);
            }}
          >
            {t("operations.gaps.libraryButton")}
          </Button>
        )}
        {isAuthority && (
          <Button
            type="button"
            onClick={() => {
              void api
                .installLicenceFile()
                .then((next) => {
                  setErrorMsg(null);
                  if (next) setLicenceNotice(next);
                })
                .catch(fail);
            }}
          >
            {t("operations.gaps.licenceButton")}
          </Button>
        )}
        {licenceNotice !== null && <p className="text-sm">{licenceNotice}</p>}
        {library && (
          <p className="text-sm">
            {t("operations.gaps.libraryInstalled", { version: formatCount(library.version, lng) })}{" "}
            {library.sources.map((source) => `${source.name} (${source.licence})`).join(", ")}
          </p>
        )}
        <form
          className="flex flex-col gap-3"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            void api
              .searchMailArchive({ query: mailQuery.trim() })
              .then((hits) => {
                setErrorMsg(null);
                setMailHits(hits);
              })
              .catch(fail);
          }}
        >
          <Field label={t("operations.gaps.mailLabel")}>
            <TextInput
              type="search"
              value={mailQuery}
              onChange={(event) => setMailQuery(event.target.value)}
              required
            />
          </Field>
          <Button type="submit">{t("operations.gaps.mailButton")}</Button>
        </form>
        {mailHits?.map((hit) => (
          <p key={`${hit.subject}-${hit.excerpt}`} className="text-sm">
            {hit.subject}: {hit.excerpt}
          </p>
        ))}
        <Button
          type="button"
          onClick={() => {
            void api
              .learning()
              .then((next) => {
                setErrorMsg(null);
                setLearned(next);
              })
              .catch(fail);
          }}
        >
          {t("operations.gaps.learningReady")}
        </Button>
        {learned && (
          <p className="text-sm">
            {learned.ready
              ? `${t("operations.gaps.learningReady")}: ${learned.win_phrases.join(", ")}`
              : t("operations.gaps.learningWait")}
          </p>
        )}
        <form
          className="flex flex-col gap-3"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            void api
              .saveProvenSetItem({ fileName: provenFile.trim(), note: provenNote.trim() })
              .then((next) => {
                setErrorMsg(null);
                setProven(next);
              })
              .catch(fail);
          }}
        >
          <Field label={t("operations.gaps.provenFileLabel")}>
            <TextInput value={provenFile} onChange={(event) => setProvenFile(event.target.value)} required />
          </Field>
          <Field label={t("operations.gaps.provenNoteLabel")}>
            <TextInput value={provenNote} onChange={(event) => setProvenNote(event.target.value)} />
          </Field>
          <Button type="submit">{t("operations.gaps.provenSave")}</Button>
        </form>
        <Button
          type="button"
          onClick={() => {
            void api
              .handOverProvenSet()
              .then((next) => {
                setErrorMsg(null);
                setProven(next);
              })
              .catch(fail);
          }}
        >
          {t("operations.gaps.provenHandOver")}
        </Button>
        {proven?.items.map((item) => (
          <p key={item.file_name} className="text-sm">
            {item.file_name}: {item.note}
          </p>
        ))}
        <InlineAlert message={errorMsg} />
      </div>
    </Panel>
  );
}

function CeremonySection({
  tenderId,
  isAuthority,
  lng,
  onUpdated,
}: {
  tenderId: TenderId;
  isAuthority: boolean;
  lng: Language;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const userZone = useSession().time_zone;
  const api = useApi();
  const [directory, setDirectory] = useState<File | null>(null);
  const [oldCode, setOldCode] = useState("");
  const [firstShare, setFirstShare] = useState("");
  const [secondShare, setSecondShare] = useState("");
  const [lost, setLost] = useState("");
  const [lostAt, setLostAt] = useState("");
  const [successor, setSuccessor] = useState("");
  const [keepCode, setKeepCode] = useState("");
  const [removed, setRemoved] = useState("");
  const [rotateRemoved, setRotateRemoved] = useState("");
  const [handOverTo, setHandOverTo] = useState("");
  const [shredFirst, setShredFirst] = useState("");
  const [shredSecond, setShredSecond] = useState("");
  const [reanchorFirst, setReanchorFirst] = useState("");
  const [reanchorSecond, setReanchorSecond] = useState("");
  const [kitFirst, setKitFirst] = useState("");
  const [kitSecond, setKitSecond] = useState("");
  const [newShares, setNewShares] = useState<string[] | null>(null);
  const [review, setReview] = useState<string[] | null>(null);
  const reviewId = useId();
  const [grantsRewritten, setGrantsRewritten] = useState(true);
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const fail = () => {
    setNotice(null);
    setErrorMsg(t("operations.ceremony.failed"));
  };
  const wrote = (eventId: string) => {
    setErrorMsg(null);
    setNotice(t("operations.ceremony.wroteNotice", { id: eventId.slice(0, 12) }));
    onUpdated();
  };
  const splitIds = (value: string) =>
    value
      .split(",")
      .map((id) => id.trim())
      .filter((id) => id.length > 0);

  const changeKitMutation = useMutation({
    mutationFn: () =>
      api.changeRecoveryKit({
        firstShare: kitFirst.trim(),
        secondShare: kitSecond.trim(),
      }),
    onSuccess: (kit) => {
      setErrorMsg(null);
      setKitFirst("");
      setKitSecond("");
      setNewShares(kit.shares);
      setGrantsRewritten(kit.grants_rewritten);
      setNotice(
        kit.grants_rewritten
          ? t("operations.ceremony.kitChangedNotice")
          : t("operations.ceremony.kitChangedRewriteNotice"),
      );
      onUpdated();
    },
    onError: fail,
  });

  const rewriteGrantsMutation = useMutation({
    mutationFn: () => api.rewriteRecoveryGrants(),
    onSuccess: () => {
      setErrorMsg(null);
      setGrantsRewritten(true);
      setNotice(t("operations.ceremony.grantsRewrittenNotice"));
      onUpdated();
    },
    onError: fail,
  });

  const recoverMutation = useMutation({
    mutationFn: async () => {
      if (directory === null) throw new Error("directory");
      return api.recoverKeys({
        tenderId,
        oldDirectory: await directory.arrayBuffer(),
        oldCode: oldCode.trim(),
        firstShare: firstShare.trim(),
        secondShare: secondShare.trim(),
      });
    },
    onSuccess: (recovered) => {
      setErrorMsg(null);
      setFirstShare("");
      setSecondShare("");
      setNotice(t("operations.ceremony.recoveredNotice", { count: recovered.epochs.length }));
      onUpdated();
    },
    onError: fail,
  });

  const loss = readWallTime(lostAt, userZone);
  const lossAt = "at" in loss ? loss.at : null;
  const proposalMutation = useMutation({
    mutationFn: async () => {
      setReview(null);
      if (lossAt === null) throw new Error("no such time");
      return api.takeOverProposal({ tenderId, lost: lost.trim(), lostAt: lossAt, successor: successor.trim() });
    },
    onSuccess: (proposal) => {
      setErrorMsg(null);
      setReview(proposal.review);
      setKeepCode(proposal.keep_code);
      setRemoved(proposal.removed.join(", "));
      setNotice(t("operations.ceremony.proposalNotice", { code: proposal.keep_code }));
    },
    onError: fail,
  });

  const takeOverMutation = useMutation({
    mutationFn: () =>
      api.takeOver({
        tenderId,
        keepCode: keepCode.trim(),
        removed: splitIds(removed),
        firstShare: firstShare.trim(),
        secondShare: secondShare.trim(),
      }),
    onSuccess: (ack) => {
      setFirstShare("");
      setSecondShare("");
      wrote(ack.event_id);
    },
    onError: fail,
  });

  const rotateMutation = useMutation({
    mutationFn: () => api.rotateKey({ tenderId, removed: splitIds(rotateRemoved) }),
    onSuccess: (ack) => wrote(ack.event_id),
    onError: fail,
  });

  const shredMutation = useMutation({
    mutationFn: () =>
      api.requestEarlyShred({ tenderId, firstShare: shredFirst.trim(), secondShare: shredSecond.trim() }),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("operations.ceremony.shredNotice"));
      onUpdated();
    },
    onError: fail,
  });
  const handOverMutation = useMutation({
    mutationFn: () => api.handOver({ tenderId, to: handOverTo.trim() }),
    onSuccess: (ack) => wrote(ack.event_id),
    onError: fail,
  });
  const reanchorMutation = useMutation({
    mutationFn: () => api.reanchor({ tenderId, firstShare: reanchorFirst.trim(), secondShare: reanchorSecond.trim() }),
    onSuccess: (ack) => {
      setReanchorFirst("");
      setReanchorSecond("");
      wrote(ack.event_id);
    },
    onError: fail,
  });
  const deliverMutation = useMutation({
    mutationFn: () => api.deliverKeys({ tenderId }),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("operations.ceremony.deliverNotice"));
      onUpdated();
    },
    onError: fail,
  });

  return (
    <Panel title={t("operations.ceremony.title")}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          proposalMutation.mutate();
        }}
      >
        <h3 className="font-semibold text-sm">{t("operations.ceremony.proposalTitle")}</h3>
        <Field label={t("operations.ceremony.lostLabel")}>
          <CodeInput value={lost} onChange={(event) => setLost(event.target.value)} />
        </Field>
        <Field
          label={t("operations.ceremony.lostAtLabel")}
          hint={t("operations.ceremony.lostAtHint", { city: zoneCity(userZone, lng) })}
        >
          <TextInput
            type="datetime-local"
            value={lostAt}
            onChange={(event) => setLostAt(event.target.value)}
            required
          />
        </Field>
        {lossAt !== null && (
          <div className="flex flex-col gap-0.5 text-sm">
            <p>{t("countdown.yours", { time: formatInstant(lossAt, userZone, lng), city: zoneCity(userZone, lng) })}</p>
            {loss.kind === "twice" && <RepeatedTime />}
          </div>
        )}
        {loss.kind === "skipped" && (
          <InlineAlert message={t("operations.deadline.skippedTime", { city: zoneCity(userZone, lng) })} />
        )}
        <Field label={t("operations.ceremony.successorLabel")}>
          <CodeInput value={successor} onChange={(event) => setSuccessor(event.target.value)} />
        </Field>
        <Button type="submit" disabled={proposalMutation.isPending || lossAt === null}>
          {t("operations.ceremony.proposalButton")}
        </Button>
        {review !== null && (
          <section
            aria-labelledby={reviewId}
            className="flex flex-col gap-1 border border-rule-strong px-3 py-2 text-sm"
          >
            <h4 id={reviewId} className="font-semibold">
              {t("operations.ceremony.reviewTitle")}
            </h4>
            <p className="max-w-[var(--prose-measure)]">
              {t(review.length > 0 ? "operations.ceremony.reviewBody" : "operations.ceremony.reviewNone")}
            </p>
            {review.length > 0 && (
              <ul className="wrap-anywhere font-mono">
                {review.map((device) => (
                  <li key={device}>{device}</li>
                ))}
              </ul>
            )}
          </section>
        )}
      </form>

      {isAuthority && (
        <>
          <form
            className="flex flex-col gap-3 border-rule border-t pt-3"
            onSubmit={(event: FormEvent) => {
              event.preventDefault();
              changeKitMutation.mutate();
            }}
          >
            <h3 className="font-semibold text-sm">{t("operations.ceremony.kitTitle")}</h3>
            <Field label={t("operations.ceremony.kitFirstShareLabel")}>
              <CodeInput value={kitFirst} onChange={(event) => setKitFirst(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.kitSecondShareLabel")}>
              <CodeInput value={kitSecond} onChange={(event) => setKitSecond(event.target.value)} />
            </Field>
            <Button type="submit" disabled={changeKitMutation.isPending}>
              {t("operations.ceremony.kitButton")}
            </Button>
            {newShares !== null && (
              <ol className="flex flex-col gap-1 text-sm">
                {newShares.map((share, index) => (
                  <li key={share}>{t("operations.ceremony.kitShare", { n: index + 1, share })}</li>
                ))}
              </ol>
            )}
            {(!grantsRewritten || newShares !== null) && (
              <Button
                type="button"
                onClick={() => rewriteGrantsMutation.mutate()}
                disabled={rewriteGrantsMutation.isPending}
              >
                {t("operations.ceremony.rewriteButton")}
              </Button>
            )}
          </form>

          <form
            className="flex flex-col gap-3 border-rule border-t pt-3"
            onSubmit={(event: FormEvent) => {
              event.preventDefault();
              recoverMutation.mutate();
            }}
          >
            <h3 className="font-semibold text-sm">{t("operations.ceremony.recoverTitle")}</h3>
            <Field label={t("operations.ceremony.directoryLabel")}>
              <FileInput onChange={(event) => setDirectory(event.target.files?.[0] ?? null)} />
            </Field>
            <Field label={t("operations.ceremony.oldCodeLabel")}>
              <CodeInput value={oldCode} onChange={(event) => setOldCode(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.firstShareLabel")}>
              <CodeInput value={firstShare} onChange={(event) => setFirstShare(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.secondShareLabel")}>
              <CodeInput value={secondShare} onChange={(event) => setSecondShare(event.target.value)} />
            </Field>
            <Button type="submit" disabled={recoverMutation.isPending || directory === null}>
              {t("operations.ceremony.recoverButton")}
            </Button>
          </form>

          <form
            className="flex flex-col gap-3 border-rule border-t pt-3"
            onSubmit={(event: FormEvent) => {
              event.preventDefault();
              takeOverMutation.mutate();
            }}
          >
            <h3 className="font-semibold text-sm">{t("operations.ceremony.takeOverTitle")}</h3>
            <Field label={t("operations.ceremony.keepCodeLabel")}>
              <CodeInput value={keepCode} onChange={(event) => setKeepCode(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.removedLabel")}>
              <CodeInput value={removed} onChange={(event) => setRemoved(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.takeOverFirstShareLabel")}>
              <CodeInput value={firstShare} onChange={(event) => setFirstShare(event.target.value)} />
            </Field>
            <Field label={t("operations.ceremony.takeOverSecondShareLabel")}>
              <CodeInput value={secondShare} onChange={(event) => setSecondShare(event.target.value)} />
            </Field>
            <Button type="submit" disabled={takeOverMutation.isPending}>
              {t("operations.ceremony.takeOverButton")}
            </Button>
          </form>

          <div className="flex flex-col gap-3 border-rule border-t pt-3">
            <Field label={t("operations.ceremony.rotateRemovedLabel")}>
              <CodeInput value={rotateRemoved} onChange={(event) => setRotateRemoved(event.target.value)} />
            </Field>
            <div>
              <ConfirmButton
                title={t("operations.ceremony.rotateConfirmTitle")}
                body={
                  splitIds(rotateRemoved).length > 0
                    ? t("operations.ceremony.rotateConfirmBody", { devices: splitIds(rotateRemoved).join(", ") })
                    : t("operations.ceremony.rotateConfirmNone")
                }
                confirmLabel={t("operations.ceremony.rotateButton")}
                onConfirm={() => rotateMutation.mutate()}
                disabled={rotateMutation.isPending}
              >
                {t("operations.ceremony.rotateButton")}
              </ConfirmButton>
            </div>
            <div className="flex flex-col gap-3">
              <h3 className="font-semibold text-sm">{t("operations.ceremony.handOverTitle")}</h3>
              <Field label={t("operations.ceremony.handOverToLabel")}>
                <CodeInput value={handOverTo} onChange={(event) => setHandOverTo(event.target.value)} />
              </Field>
              <ConfirmButton
                title={t("operations.ceremony.handOverConfirmTitle")}
                body={t("operations.ceremony.handOverConfirmBody", { device: handOverTo.trim() })}
                confirmLabel={t("operations.ceremony.handOverButton")}
                onConfirm={() => handOverMutation.mutate()}
                disabled={handOverMutation.isPending || handOverTo.trim() === ""}
              >
                {t("operations.ceremony.handOverButton")}
              </ConfirmButton>
            </div>
            <form
              className="flex flex-col gap-3"
              onSubmit={(event: FormEvent) => {
                event.preventDefault();
                shredMutation.mutate();
              }}
            >
              <h3 className="font-semibold text-sm">{t("operations.ceremony.shredTitle")}</h3>
              <Field label={t("operations.ceremony.shredFirstShareLabel")}>
                <CodeInput value={shredFirst} onChange={(event) => setShredFirst(event.target.value)} />
              </Field>
              <Field label={t("operations.ceremony.shredSecondShareLabel")}>
                <CodeInput value={shredSecond} onChange={(event) => setShredSecond(event.target.value)} />
              </Field>
              <Button type="submit" disabled={shredMutation.isPending}>
                {t("operations.ceremony.shredButton")}
              </Button>
            </form>
            <form
              className="flex flex-col gap-3"
              onSubmit={(event: FormEvent) => {
                event.preventDefault();
                reanchorMutation.mutate();
              }}
            >
              <h3 className="font-semibold text-sm">{t("operations.ceremony.reanchorTitle")}</h3>
              <Field label={t("operations.ceremony.reanchorFirstShareLabel")}>
                <CodeInput value={reanchorFirst} onChange={(event) => setReanchorFirst(event.target.value)} />
              </Field>
              <Field label={t("operations.ceremony.reanchorSecondShareLabel")}>
                <CodeInput value={reanchorSecond} onChange={(event) => setReanchorSecond(event.target.value)} />
              </Field>
              <Button type="submit" disabled={reanchorMutation.isPending}>
                {t("operations.ceremony.reanchorButton")}
              </Button>
            </form>
            <Button type="button" onClick={() => deliverMutation.mutate()} disabled={deliverMutation.isPending}>
              {t("operations.ceremony.deliverButton")}
            </Button>
          </div>
        </>
      )}

      <PanelFeedback notice={notice} error={errorMsg} />
    </Panel>
  );
}

function downloadBytes(filename: string, bytes: number[]) {
  const blob = new Blob([new Uint8Array(bytes)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

function DirectorySection() {
  const { t } = useTranslation();
  const rows = useId();
  const api = useApi();
  const queryClient = useQueryClient();
  const [publicKeys, setPublicKeys] = useState("");
  const [keyId, setKeyId] = useState("");
  const [role, setRole] = useState("department_lead");
  const [code, setCode] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data } = useQuery({ queryKey: ["directory"], queryFn: () => api.directoryView() });
  const fail = () => {
    setNotice(null);
    setErrorMsg(t("operations.ceremony.failed"));
  };
  const refresh = (listed: DirectoryView) => {
    setErrorMsg(null);
    queryClient.setQueryData(["directory"], listed);
  };
  const addMutation = useMutation({
    mutationFn: () => {
      const symbols = CodeSymbols.parse(code);
      return api.addDirectoryDevice({
        publicKeys: publicKeys.trim(),
        keyId: keyId.trim(),
        role,
        fingerprintCode: symbols,
      });
    },
    onSuccess: (listed) => {
      refresh(listed);
      setNotice(t("operations.ceremony.signedNotice", { serial: listed.serial }));
    },
    onError: fail,
  });
  const inactiveMutation = useMutation({
    mutationFn: (deviceId: string) => api.markDirectoryInactive({ deviceId }),
    onSuccess: refresh,
    onError: fail,
  });
  const signMutation = useMutation({
    mutationFn: () => api.signDirectory(),
    onSuccess: (signed) => {
      setErrorMsg(null);
      downloadBytes(`directory-${signed.serial}.json`, signed.signed);
      setNotice(t("operations.ceremony.signedNotice", { serial: signed.serial }));
      void queryClient.invalidateQueries({ queryKey: ["directory"] });
    },
    onError: fail,
  });
  return (
    <Panel title={t("operations.ceremony.directoryTitle")}>
      {data && (
        <>
          <p className="text-ink-2 text-sm">{t("operations.ceremony.directorySerial", { serial: data.serial })}</p>
          <p className="font-mono text-sm">{t("operations.ceremony.directoryCode", { code: data.authority_code })}</p>
          <ul className="flex flex-col gap-2">
            {data.devices.map((row) => (
              <li key={row.device_id} className="flex flex-wrap items-center gap-2 text-sm">
                <span id={`${rows}-${row.device_id}`} className="break-all">
                  {t("operations.ceremony.directoryDevice", {
                    role: t(`role.${row.role}`),
                    status: t(`operations.ceremony.deviceStatus.${row.status}`),
                    device: row.device_id,
                  })}
                </span>
                {row.role !== "authority" && row.status === "active" && (
                  <ConfirmButton
                    title={t("operations.ceremony.inactiveConfirmTitle")}
                    body={t("operations.ceremony.inactiveConfirmBody", {
                      role: t(`role.${row.role}`),
                      device: row.device_id,
                    })}
                    confirmLabel={t("operations.ceremony.markInactive")}
                    onConfirm={() => inactiveMutation.mutate(row.device_id)}
                    disabled={inactiveMutation.isPending}
                    describedBy={`${rows}-${row.device_id}`}
                  >
                    {t("operations.ceremony.markInactive")}
                  </ConfirmButton>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      <form
        className="flex flex-col gap-3 border-rule border-t pt-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          addMutation.mutate();
        }}
      >
        <h3 className="font-semibold text-sm">{t("operations.ceremony.addTitle")}</h3>
        <Field label={t("operations.ceremony.publicKeysLabel")}>
          <CodeInput value={publicKeys} onChange={(event) => setPublicKeys(event.target.value)} />
        </Field>
        <Field label={t("operations.ceremony.keyIdLabel")}>
          <CodeInput value={keyId} onChange={(event) => setKeyId(event.target.value)} />
        </Field>
        <Field label={t("operations.ceremony.roleLabel")}>
          <SelectInput value={role} onChange={(event) => setRole(event.target.value)}>
            <option value="department_lead">{t("role.department_lead")}</option>
            <option value="bid_manager">{t("role.bid_manager")}</option>
            <option value="authority">{t("role.authority")}</option>
          </SelectInput>
        </Field>
        <Field label={t("operations.ceremony.addCodeLabel")}>
          <CodeInput value={code} onChange={(event) => setCode(event.target.value)} />
        </Field>
        <Button type="submit" disabled={addMutation.isPending}>
          {t("operations.ceremony.addButton")}
        </Button>
      </form>
      <Button type="button" onClick={() => signMutation.mutate()} disabled={signMutation.isPending}>
        {t("operations.ceremony.signButton")}
      </Button>
      <PanelFeedback notice={notice} error={errorMsg} />
    </Panel>
  );
}

function KeyRingSection() {
  const { t } = useTranslation();
  const rows = useId();
  const api = useApi();
  const queryClient = useQueryClient();
  const [successor, setSuccessor] = useState("");
  const [holderName, setHolderName] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data } = useQuery({ queryKey: ["key-ring"], queryFn: () => api.keyRingView() });
  const fail = () => {
    setNotice(null);
    setErrorMsg(t("operations.ceremony.failed"));
  };
  const refresh = () => {
    setErrorMsg(null);
    void queryClient.invalidateQueries({ queryKey: ["key-ring"] });
    void queryClient.invalidateQueries({ queryKey: ["directory"] });
  };
  const revokeMutation = useMutation({
    mutationFn: (keyId: string) => api.revokeKey({ keyId }),
    onSuccess: (change) => {
      refresh();
      setNotice(t("operations.ceremony.revokeNotice", { key: change.key_id }));
    },
    onError: fail,
  });
  const reassignMutation = useMutation({
    mutationFn: (keyId: string) => api.reassignKey({ keyId, successor: successor.trim() }),
    onSuccess: (change) => {
      refresh();
      setNotice(t("operations.ceremony.reassignNotice", { key: change.key_id, person: successor.trim() }));
    },
    onError: fail,
  });
  const renameMutation = useMutation({
    mutationFn: (keyId: string) => api.renameKey({ keyId, person: holderName.trim() }),
    onSuccess: (ring, keyId) => {
      refresh();
      const named = ring.holders.find((holder) => holder.key_id === keyId);
      setNotice(t("operations.ceremony.renameNotice", { key: keyId, person: named?.person ?? holderName.trim() }));
    },
    onError: fail,
  });
  return (
    <Panel title={t("operations.ceremony.keyRingTitle")}>
      {data && (
        <ul className="flex flex-col gap-2">
          {data.holders.map((holder: KeyRing["holders"][number]) => (
            <li key={holder.key_id} className="flex flex-wrap items-center gap-2 text-sm">
              <span id={`${rows}-${holder.key_id}`}>
                {t("operations.ceremony.keyHolder", {
                  person: holder.person,
                  role: t(`role.${holder.role}`),
                  status: t(`operations.ceremony.keyStatus.${holder.status}`),
                })}
              </span>
              {holder.role !== "authority" && holder.status !== "revoked" && (
                <>
                  <ConfirmButton
                    title={t("operations.ceremony.revokeConfirmTitle", { person: holder.person })}
                    body={t("operations.ceremony.revokeConfirmBody")}
                    confirmLabel={t("operations.ceremony.revokeButton")}
                    onConfirm={() => revokeMutation.mutate(holder.key_id)}
                    disabled={revokeMutation.isPending}
                    describedBy={`${rows}-${holder.key_id}`}
                  >
                    {t("operations.ceremony.revokeButton")}
                  </ConfirmButton>
                  <ConfirmButton
                    title={t("operations.ceremony.reassignConfirmTitle", { person: holder.person })}
                    body={t("operations.ceremony.reassignConfirmBody", {
                      person: holder.person,
                      successor: successor.trim(),
                    })}
                    confirmLabel={t("operations.ceremony.reassignButton")}
                    onConfirm={() => reassignMutation.mutate(holder.key_id)}
                    disabled={reassignMutation.isPending || successor.trim().length === 0}
                    describedBy={`${rows}-${holder.key_id}`}
                  >
                    {t("operations.ceremony.reassignButton")}
                  </ConfirmButton>
                  <Button
                    type="button"
                    aria-describedby={`${rows}-${holder.key_id}`}
                    onClick={() => renameMutation.mutate(holder.key_id)}
                    disabled={renameMutation.isPending || holderName.trim().length === 0}
                  >
                    {t("operations.ceremony.renameButton")}
                  </Button>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      <Field label={t("operations.ceremony.successorNameLabel")}>
        <TextInput value={successor} onChange={(event) => setSuccessor(event.target.value)} />
      </Field>
      <Field label={t("operations.ceremony.holderNameLabel")}>
        <TextInput value={holderName} onChange={(event) => setHolderName(event.target.value)} />
      </Field>
      <PanelFeedback notice={notice} error={errorMsg} />
    </Panel>
  );
}

function WorkpacksTopologySection({
  activeTenderId,
  workpacks,
  lng,
  onUpdated,
}: {
  activeTenderId: TenderId;
  workpacks: WorkpacksOverview;
  lng: Language;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const navigate = useNavigate();
  const [title, setTitle] = useState("");
  const [buyer, setBuyer] = useState("");
  const [referenceNo, setReferenceNo] = useState("");
  const [jurisdiction, setJurisdiction] = useState("");
  const [joinId, setJoinId] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const createMutation = useMutation({
    mutationFn: () =>
      api.createWorkpack({
        title: title.trim(),
        buyer: buyer.trim() || null,
        referenceNo: referenceNo.trim() || null,
        jurisdiction: jurisdiction.trim() || null,
      }),
    onSuccess: (summary) => {
      setErrorMsg(null);
      setTitle("");
      setBuyer("");
      setReferenceNo("");
      setJurisdiction("");
      setNotice(t("workpack.createdNotice", { id: summary.tender_id.slice(0, 12) }));
      onUpdated();
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("workpack.createFailed"));
    },
  });

  const joinMutation = useMutation({
    mutationFn: (rawId: string) => api.joinWorkpack({ tenderId: TenderId.parse(rawId.trim().toLowerCase()) }),
    onSuccess: (summary) => {
      setErrorMsg(null);
      setJoinId("");
      setNotice(t("workpack.joinedNotice", { title: summary.title, id: summary.tender_id.slice(0, 12) }));
      onUpdated();
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("workpack.joinFailed"));
    },
  });

  const handleCreate = (e: FormEvent) => {
    e.preventDefault();
    if (title.trim()) createMutation.mutate();
  };

  const handleJoin = (e: FormEvent) => {
    e.preventDefault();
    const cleaned = joinId.trim().toLowerCase();
    if (!/^[0-9a-f]{64}$/.test(cleaned)) {
      setNotice(null);
      setErrorMsg(t("workpack.joinFailed"));
      return;
    }
    joinMutation.mutate(cleaned);
  };

  const copyId = async (id: string) => {
    try {
      await copyText(id);
      setErrorMsg(null);
      setNotice(t("workpack.idCopied"));
    } catch {
      setNotice(null);
      setErrorMsg(t("workpack.idCopyFailed", { id }));
    }
  };

  return (
    <Panel
      title={t("workpack.panelTitle")}
      subtitle={t("workpack.panelSubtitle")}
      headerAction={
        <Chip wrap look={{ icon: GoIcon, className: "text-go bg-go-wash border-go" }}>
          {t(`workpack.transport.${workpacks.transport_mode}`)}
        </Chip>
      }
    >
      <DataTable caption={t("workpack.panelTitle")}>
        <thead className="border-rule-strong border-b text-ink-2">
          <tr>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colTender")}
            </th>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colWorkpackId")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("workpack.colEpoch")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("workpack.colSections")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("workpack.colVersions")}
            </th>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colActions")}
            </th>
          </tr>
        </thead>
        <tbody>
          {workpacks.workpacks.map((wp) => (
            <tr key={wp.tender_id} className="border-rule border-b align-middle last:border-b-0">
              <th scope="row" className={ROW_TH_CLASS}>
                <span className="block font-semibold">{wp.title}</span>
                <span className="block font-normal text-ink-2 text-xs">
                  {t(`polish.tenderStatus.${wp.status}`)}
                  {wp.tender_id === activeTenderId && ` · ${t("workpack.activeBadge")}`}
                </span>
              </th>
              <td className={`${TD_CLASS} font-mono text-ink-2 text-xs`}>{wp.tender_id.slice(0, 16)}…</td>
              <td className={`${TD_CLASS} text-right`}>{formatCount(wp.key_epoch, lng)}</td>
              <td className={`${TD_CLASS} text-right`}>
                {formatCount(wp.published_sections, lng)} / {formatCount(wp.total_sections, lng)}
              </td>
              <td className={`${TD_CLASS} text-right`}>{formatCount(wp.published_versions, lng)}</td>
              <td className={`${TD_CLASS} whitespace-nowrap`}>
                <div className="flex flex-wrap items-center gap-2">
                  <Button type="button" onClick={() => void copyId(wp.tender_id)}>
                    {t("workpack.copyIdButton")}
                  </Button>
                  {wp.tender_id !== activeTenderId && (
                    <Button
                      type="button"
                      onClick={() =>
                        void navigate({ to: "/tenders/$tenderId/desk", params: { tenderId: wp.tender_id } })
                      }
                    >
                      {t("workpack.openButton")}
                    </Button>
                  )}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </DataTable>

      <div className="grid gap-4 border-rule border-t pt-3 lg:grid-cols-2">
        <form onSubmit={handleCreate} className="flex flex-col gap-3">
          <h3 className="font-semibold text-sm">{t("workpack.createTitle")}</h3>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t("workpack.titleLabel")}>
              <TextInput
                type="text"
                required
                maxLength={160}
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
            </Field>
            <Field label={t("workpack.buyerLabel")}>
              <TextInput type="text" maxLength={160} value={buyer} onChange={(e) => setBuyer(e.target.value)} />
            </Field>
            <Field label={t("workpack.refLabel")}>
              <TextInput
                type="text"
                maxLength={120}
                value={referenceNo}
                onChange={(e) => setReferenceNo(e.target.value)}
              />
            </Field>
            <Field label={t("workpack.jurisdictionLabel")}>
              <TextInput
                type="text"
                maxLength={120}
                value={jurisdiction}
                onChange={(e) => setJurisdiction(e.target.value)}
              />
            </Field>
          </div>
          <div>
            <Button type="submit" disabled={createMutation.isPending || title.trim().length === 0}>
              {t("workpack.createButton")}
            </Button>
          </div>
        </form>

        <form onSubmit={handleJoin} className="flex flex-col gap-3">
          <h3 className="font-semibold text-sm">{t("workpack.joinTitle")}</h3>
          <Field label={t("workpack.joinIdLabel")}>
            <TextInput
              type="text"
              maxLength={64}
              value={joinId}
              onChange={(e) => setJoinId(e.target.value)}
              placeholder="01010101…"
              className="w-full font-mono text-xs"
            />
          </Field>
          <div>
            <Button type="submit" disabled={joinMutation.isPending || joinId.trim().length === 0}>
              {t("workpack.joinButton")}
            </Button>
          </div>
        </form>
      </div>

      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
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

  const [headerNotice, setHeaderNotice] = useState<string | null>(null);
  const [headerError, setHeaderError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<TenderOutcome>("withdrawn");
  const [debrief, setDebrief] = useState("");
  const [baselineHours, setBaselineHours] = useState("");
  const [actualHours, setActualHours] = useState("");
  const [contractValueBand, setContractValueBand] = useState("");
  const [currency, setCurrency] = useState("");
  const [lossReasonCode, setLossReasonCode] = useState("");
  const [outcomeNotice, setOutcomeNotice] = useState<string | null>(null);
  const [outcomeError, setOutcomeError] = useState<string | null>(null);
  const [closing, setClosing] = useState<{ base: number; actual: number } | null>(null);

  const parseWholeHours = (raw: string): number | null => {
    const trimmed = raw.trim();
    if (!/^\d+$/.test(trimmed)) return null;
    const n = Number.parseInt(trimmed, 10);
    return Number.isSafeInteger(n) && n >= 0 && n <= 100_000 ? n : null;
  };

  const [{ data: overview }, { data: readiness }, { data: modeB }, { data: workpacks }, { data: desk }] =
    useSuspenseQueries({
      queries: [
        { queryKey: ["operations", tenderId], queryFn: () => api.operationsOverview({ tenderId }) },
        { queryKey: ["readiness-detail", tenderId], queryFn: () => api.readinessDetail({ tenderId }) },
        { queryKey: ["mode-b-status"], queryFn: () => api.modeBStatus() },
        { queryKey: ["workpacks"], queryFn: () => api.listWorkpacks() },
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
        lossReasonCode: lossReasonCode.trim() || null,
      }),
    onSuccess: () => {
      setOutcomeError(null);
      setDebrief("");
      setContractValueBand("");
      setCurrency("");
      setLossReasonCode("");
      setBaselineHours("");
      setActualHours("");
      void invalidateAll();
      setOutcomeNotice(t("operations.successLog.recordedNotice"));
    },
    onError: (err) => {
      setOutcomeNotice(null);
      if (!(err instanceof CoreRefusal && err.code === "denied")) {
        setOutcomeError(t("operations.successLog.refusedNotice"));
      }
    },
  });

  const exportIcsMutation = useMutation({
    mutationFn: () => api.exportCalendarIcs({ tenderId }),
    onSuccess: (ics) => {
      downloadText(`koteviq-${tenderId.slice(0, 8)}.ics`, "text/calendar;charset=utf-8", ics);
      headerDone(t("operations.icsExported"));
    },
    onError: headerFailed,
  });

  const exportAuditMutation = useMutation({
    mutationFn: () => api.exportAuditLog(),
    onSuccess: (json) => {
      downloadText("koteviq-signed-audit-log.json", "application/json;charset=utf-8", json);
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

      <WorkpacksTopologySection activeTenderId={tenderId} workpacks={workpacks} lng={lng} onUpdated={invalidateAll} />

      <CeremonySection tenderId={tenderId} isAuthority={isAuthority} lng={lng} onUpdated={invalidateAll} />

      {isAuthority && <DirectorySection />}

      {isAuthority && <KeyRingSection />}

      <InterrogationSection tenderId={tenderId} lng={lng} />

      <IntakeAndDeadlineSection
        tenderId={tenderId}
        mainDocId={mainDocId}
        confirmed={desk.tender.confirmed}
        isAuthority={isAuthority}
        lng={lng}
        onUpdated={invalidateAll}
      />

      <SecurityPostureSection overview={overview} lng={lng} onLockMutated={invalidateAll} />

      <ModeBPolicySection modeB={modeB} isAuthority={isAuthority} onUpdated={invalidateAll} />

      <HeritageFoldersSection overview={overview} lng={lng} onUpdated={invalidateAll} />

      <GapsSection tenderId={tenderId} isAuthority={isAuthority} lng={lng} />

      <Panel title={t("operations.alertsTitle")}>
        {overview.in_app_alerts.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("operations.alertsEmpty")}</p>
        ) : (
          <ul className="text-sm">
            {overview.in_app_alerts.map((alert) => (
              <li
                key={`${alert.code}-${alert.created_at}-${alert.summary}`}
                className="flex flex-wrap items-center justify-between gap-2 border-rule border-b py-2.5 last:border-b-0"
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
      </Panel>

      <Panel title={t("operations.successLog.title")}>
        {isAuthority && (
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
                body={t("operations.successLog.confirmBody", {
                  outcome: t(`operations.successLog.outcome.${outcome}`),
                })}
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
              <Field label={t("operations.successLog.lossReasonLabel")}>
                <TextInput
                  type="text"
                  maxLength={60}
                  value={lossReasonCode}
                  onChange={(e) => setLossReasonCode(e.target.value)}
                  placeholder="price_gap / capacity"
                />
              </Field>
            </div>
            <StatusRegion tone="go" message={outcomeNotice} />
            <InlineAlert message={outcomeError} />
          </form>
        )}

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
      </Panel>
    </div>
  );
}

function SuccessLogRow({ row, lng }: { row: OperationsOverview["success_log"][number]; lng: Language }) {
  const { t } = useTranslation();
  const deltaClass = row.hours_delta > 0 ? "text-go" : row.hours_delta < 0 ? "text-nogo" : "text-ink-2";
  const deltaText =
    row.hours_delta > 0
      ? t("operations.successLog.hoursSaved", { h: formatCount(row.hours_delta, lng) })
      : row.hours_delta < 0
        ? t("operations.successLog.hoursOverrun", { h: formatCount(Math.abs(row.hours_delta), lng) })
        : t("operations.successLog.hoursZero");
  const metaParts = [row.contract_value_band, row.currency, row.loss_reason_code].filter(Boolean);

  return (
    <tr className="border-rule border-b align-top">
      <th scope="row" className={ROW_TH_CLASS}>
        {row.title}
      </th>
      <td className={TD_CLASS}>{t(`operations.successLog.outcome.${row.outcome}`)}</td>
      <td className={`${TD_CLASS} text-right`}>{row.score_bps === null ? "—" : formatPercent(row.score_bps, lng)}</td>
      <td className={`${TD_CLASS} text-right font-semibold ${deltaClass}`}>
        <span className="inline-flex items-center justify-end gap-1">
          {row.hours_delta > 0 ? <GoIcon /> : row.hours_delta < 0 ? <NoGoIcon /> : null}
          {deltaText}
        </span>
      </td>
      <td className={`${TD_CLASS} text-ink-2`}>
        <span>{row.debrief || "—"}</span>
        {metaParts.length > 0 && <span className="block font-mono text-xs">{metaParts.join(" · ")}</span>}
      </td>
    </tr>
  );
}
