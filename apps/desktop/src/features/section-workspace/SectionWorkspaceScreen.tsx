import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type {
  HeritageHit,
  PlainDate,
  ReqId,
  Requirement,
  RequirementStatus,
  ScoreLine,
  SectionWorkspace,
  TenderId,
} from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatPercent, formatPlainDate, tenderToday } from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip } from "../../shared/ui/chip";
import { Expiry } from "../../shared/ui/expiry";
import { AlertIcon, BlockedIcon, ExternalIcon, GoIcon, LockIcon, SearchIcon } from "../../shared/ui/icons";
import { MaterialItem } from "../../shared/ui/material";
import { REQUIREMENT_STATUS_LOOK } from "../../shared/ui/requirement-status";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";

const EDITABLE_STATUSES: readonly RequirementStatus[] = ["in_progress", "met", "partly_met", "not_met", "not_found"];

const QUALIFIES_A_MET_CLAIM: Record<ScoreLine["reason"], boolean> = {
  met_with_evidence: false,
  met_by_authority_reason: true,
  met_but_evidence_expired: true,
  met_without_evidence: true,
  partly_met: false,
  not_met: false,
  not_found: false,
  not_answered_yet: false,
};

function MissingItemForm({ tenderId, reqId, onDone }: { tenderId: TenderId; reqId: ReqId; onDone: () => void }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [brief, setBrief] = useState("");
  const [dueDate, setDueDate] = useState("");
  const logMutation = useMutation({
    mutationFn: () =>
      api.logMissingItem({
        tenderId,
        reqId,
        brief: brief.trim(),
        dueDate: dueDate ? (dueDate as PlainDate) : null,
      }),
    onSuccess: (updated) => {
      queryClient.setQueryData(["my-section", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      setBrief("");
      setDueDate("");
      onDone();
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (brief.trim().length > 0) logMutation.mutate();
  };

  return (
    <form onSubmit={submit} className="mt-2 flex flex-wrap items-end gap-3 border border-rule bg-paper p-3 text-xs">
      <label className="flex min-w-56 flex-1 flex-col gap-1">
        <span className="font-medium text-ink">{t("workspace.missingBriefLabel")}</span>
        <input
          type="text"
          required
          maxLength={180}
          value={brief}
          onChange={(e) => setBrief(e.target.value)}
          placeholder={t("workspace.missingBriefPlaceholder")}
          className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
        />
      </label>
      <label className="flex flex-col gap-1">
        <span className="font-medium text-ink">{t("workspace.missingDueLabel")}</span>
        <input
          type="date"
          value={dueDate}
          onChange={(e) => setDueDate(e.target.value)}
          className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-sm"
        />
      </label>
      <Button type="submit" disabled={logMutation.isPending || brief.trim().length === 0}>
        {t("workspace.missingSubmit")}
      </Button>
    </form>
  );
}

function EvidenceSummary({ requirement, today }: { requirement: Requirement; today: PlainDate }) {
  const { t } = useTranslation();
  return (
    <p className="text-ink-2 text-xs">
      {requirement.evidence.length === 0
        ? t("explain.noEvidence")
        : requirement.evidence.map((e, i) => (
            <span key={e.evidence_id}>
              {i > 0 && "; "}
              {t(`evidenceForm.${e.form}`)}
              {e.expires_on && <Expiry on={e.expires_on} today={today} />}
            </span>
          ))}
    </p>
  );
}

function StatusEditor({
  clause,
  status,
  disabled,
  onChange,
}: {
  clause: string;
  status: RequirementStatus;
  disabled: boolean;
  onChange: (next: RequirementStatus) => void;
}) {
  const { t } = useTranslation();
  return (
    <label className="flex items-center gap-2 border border-rule bg-paper px-3 py-2 text-xs">
      <span className="font-medium text-ink">{t("workspace.statusLabel")}</span>
      <select
        aria-label={`${t("workspace.statusLabel")} — ${clause}`}
        value={status}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value as RequirementStatus)}
        className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2 text-xs"
      >
        {(status === "extracted" || status === "assigned") && (
          <option value={status} disabled>
            {t(`requirementStatus.${status}`)}
          </option>
        )}
        {EDITABLE_STATUSES.map((st) => (
          <option key={st} value={st}>
            {t(`requirementStatus.${st}`)}
          </option>
        ))}
      </select>
    </label>
  );
}

function RequirementNotices({
  blocks,
  reason,
  statusError,
  missingLogged,
}: {
  blocks: boolean;
  reason: ScoreLine["reason"] | null;
  statusError: string | null;
  missingLogged: boolean;
}) {
  const { t } = useTranslation();
  return (
    <>
      {statusError && (
        <p
          role="alert"
          className="inline-flex items-center gap-1.5 border border-nogo bg-nogo-wash px-2.5 py-1.5 font-semibold text-nogo text-xs"
        >
          <BlockedIcon />
          {statusError}
        </p>
      )}
      {missingLogged && (
        <p role="status" className="font-medium text-go text-xs">
          {t("workspace.missingLogged")}
        </p>
      )}
      {(blocks || reason) && (
        <p className="flex flex-wrap items-center gap-x-2 text-sm">
          {blocks && (
            <span className="inline-flex items-center gap-1 font-semibold text-nogo">
              <BlockedIcon />
              {t("bucket.blocker")}
            </span>
          )}
          {reason && <span className="font-medium">{t(`reason.${reason}`)}</span>}
        </p>
      )}
    </>
  );
}

function RequirementRow({
  tenderId,
  requirement,
  line,
  workspace,
  today,
}: {
  tenderId: TenderId;
  requirement: Requirement;
  line: ScoreLine | undefined;
  workspace: SectionWorkspace;
  today: PlainDate;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [statusError, setStatusError] = useState<string | null>(null);
  const [editingStatus, setEditingStatus] = useState(false);
  const [showMissingForm, setShowMissingForm] = useState(false);
  const [missingLogged, setMissingLogged] = useState(false);

  const statusMutation = useMutation({
    mutationFn: (status: RequirementStatus) =>
      api.updateRequirementStatus({ tenderId, reqId: requirement.req_id, status }),
    onSuccess: (updated) => {
      setStatusError(null);
      setEditingStatus(false);
      queryClient.setQueryData(["my-section", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    },
    onError: (error) => {
      if (error instanceof CoreRefusal && error.code === "refused") {
        setStatusError(t("workspace.c04Refusal"));
      } else {
        setStatusError(t("workspace.updateFailed"));
      }
    },
  });

  const doc = workspace.documents.find((d) => d.doc_id === requirement.doc_id);
  const sourceLabel = t("workspace.openSource", {
    clause: requirement.clause_ref ?? "?",
    page: requirement.page,
    document: doc?.file_name ?? t("workspace.unknownDocument"),
  });
  const material = workspace.material.filter((m) => m.req_id === requirement.req_id);
  const blocks = line?.blocks_gate === true;
  const reason = line && QUALIFIES_A_MET_CLAIM[line.reason] ? line.reason : null;

  return (
    <li
      className={`flex flex-col gap-2 border-rule border-b py-3 last:border-b-0 ${blocks ? "-mx-4 bg-nogo-wash px-4" : ""}`}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Chip look={REQUIREMENT_STATUS_LOOK[requirement.status]}>{t(`requirementStatus.${requirement.status}`)}</Chip>
        {requirement.pass_fail && (
          <span className="font-semibold text-ink text-xs tracking-wide">{t("workspace.passFail")}</span>
        )}
        <SourceClauseButton docId={requirement.doc_id} page={requirement.page} label={sourceLabel} />
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <Button aria-expanded={editingStatus} onClick={() => setEditingStatus((prev) => !prev)}>
            {t("workspace.updateStatusToggle")}
          </Button>
          <Button aria-expanded={showMissingForm} onClick={() => setShowMissingForm((prev) => !prev)}>
            {t("workspace.logMissingToggle")}
          </Button>
        </div>
      </div>

      {editingStatus && (
        <StatusEditor
          clause={requirement.clause_ref ?? requirement.req_id}
          status={requirement.status}
          disabled={statusMutation.isPending}
          onChange={(next) => statusMutation.mutate(next)}
        />
      )}

      <RequirementNotices blocks={blocks} reason={reason} statusError={statusError} missingLogged={missingLogged} />

      <p className="max-w-[75ch]">{requirement.quote}</p>

      <EvidenceSummary requirement={requirement} today={today} />

      {showMissingForm && (
        <MissingItemForm
          tenderId={tenderId}
          reqId={requirement.req_id}
          onDone={() => {
            setShowMissingForm(false);
            setMissingLogged(true);
          }}
        />
      )}

      {material.length > 0 && (
        <div>
          <h3 className="text-ink-2 text-xs">{t("workspace.material")}</h3>
          <ul className="mt-1 flex flex-col gap-1">
            {material.map((m) => (
              <MaterialItem key={`${m.origin}:${m.title}`} item={m} />
            ))}
          </ul>
        </div>
      )}
    </li>
  );
}

function HeritageHitRow({
  hit,
  targetReqId,
  busy,
  onAttach,
}: {
  hit: HeritageHit;
  targetReqId: ReqId | null;
  busy: boolean;
  onAttach: (hit: HeritageHit) => void;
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
          <span
            className={`inline-flex items-center gap-1 rounded-sm border px-1.5 py-0.5 font-semibold text-xs ${
              hit.ownership === "ours" ? "border-go bg-go-wash text-go" : "border-mid bg-mid-wash text-mid"
            }`}
          >
            {hit.ownership === "ours" ? <GoIcon /> : <AlertIcon />}
            {t(`workspace.ownership.${hit.ownership}`)}
          </span>
          {hit.stale && <span className="font-semibold text-mid text-xs">{t("material.stale")}</span>}
          <span className="font-semibold text-xs">
            {t("workspace.heritageRrf", { score: formatPercent(hit.rrf_score_bp, lng).replace("%", "").trim() })}
          </span>
        </div>
        {targetReqId !== null && (
          <Button disabled={busy} onClick={() => onAttach(hit)}>
            {t("workspace.attachButton")}
          </Button>
        )}
      </div>
      <p className="font-semibold">{hit.title}</p>
      <p className="max-w-prose text-ink-2 text-xs">{hit.excerpt}</p>
      <p className="text-ink-2 text-xs">
        {hit.source && `${hit.source}`}
        {hit.jurisdiction && ` · ${hit.jurisdiction}`}
        {hit.effective_date && ` · ${t("material.effective", { date: formatPlainDate(hit.effective_date, lng) })}`}
        {hit.doc_date && ` · ${t("explain.dated", { date: formatPlainDate(hit.doc_date, lng) })}`}
        {hit.expires_on && ` · ${t("explain.expires", { date: formatPlainDate(hit.expires_on, lng) })}`}
        {hit.lexical_rank !== null && hit.semantic_rank !== null && (
          <>
            {" · "}
            {t("workspace.heritageRanks", {
              lex: formatCount(hit.lexical_rank, lng),
              sem: formatCount(hit.semantic_rank, lng),
            })}
          </>
        )}
      </p>
    </li>
  );
}

function HeritageSearchPanel({
  tenderId,
  liveRequirements,
}: {
  tenderId: TenderId;
  liveRequirements: readonly Requirement[];
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const headingId = useId();
  const [input, setInput] = useState("");
  const [submittedQuery, setSubmittedQuery] = useState("");
  const [targetReqId, setTargetReqId] = useState<ReqId | "">(liveRequirements[0]?.req_id ?? "");
  const [notice, setNotice] = useState<string | null>(null);

  const effectiveTarget =
    liveRequirements.find((r) => r.req_id === targetReqId)?.req_id ?? liveRequirements[0]?.req_id ?? null;

  const { data: searchResult } = useQuery({
    queryKey: ["heritage-search", tenderId, submittedQuery],
    queryFn: () => api.heritageSearch({ tenderId, query: submittedQuery }),
  });

  const attachMutation = useMutation({
    mutationFn: (hit: HeritageHit) => {
      if (effectiveTarget === null) throw new Error("no target requirement");
      return api.attachEvidence({
        tenderId,
        reqId: effectiveTarget,
        contentHash: hit.content_hash,
        form: "whole_file",
        docDate: hit.doc_date,
        expiresOn: hit.expires_on,
      });
    },
    onSuccess: (updated) => {
      queryClient.setQueryData(["my-section", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
      setNotice(t("workspace.attachedNotice"));
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setSubmittedQuery(input.trim());
  };

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
        <h2 id={headingId} className="font-semibold text-lg">
          {t("workspace.heritageTitle")}
        </h2>
        {searchResult && <span className="font-mono text-ink-2 text-xs">{searchResult.engine}</span>}
      </div>
      <form onSubmit={submit} className="mb-3 flex flex-wrap items-end gap-3">
        <label className="flex min-w-60 flex-1 flex-col gap-1 text-xs">
          <span className="text-ink-2">{t("workspace.heritageLabel")}</span>
          <input
            type="search"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder={t("workspace.heritagePlaceholder")}
            className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
          />
        </label>
        {liveRequirements.length > 0 && (
          <label className="flex flex-col gap-1 text-xs">
            <span className="text-ink-2">{t("workspace.targetRequirement")}</span>
            <select
              value={effectiveTarget ?? ""}
              onChange={(e) => setTargetReqId(e.target.value as ReqId)}
              className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
            >
              {liveRequirements.map((r) => (
                <option key={r.req_id} value={r.req_id}>
                  {t("explain.clause", { clause: r.clause_ref ?? "?", page: r.page })}
                </option>
              ))}
            </select>
          </label>
        )}
        <Button type="submit">
          <SearchIcon />
          {t("workspace.heritageSubmit")}
        </Button>
      </form>
      {notice && (
        <p role="status" className="mb-3 border border-go bg-go-wash px-3 py-1.5 font-semibold text-go text-xs">
          {notice}
        </p>
      )}
      {searchResult &&
        (searchResult.hits.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("workspace.heritageEmpty")}</p>
        ) : (
          <ul className="flex flex-col gap-2">
            {searchResult.hits.map((hit) => (
              <HeritageHitRow
                key={hit.hit_id}
                hit={hit}
                targetReqId={effectiveTarget}
                busy={attachMutation.isPending}
                onAttach={(chosen) => attachMutation.mutate(chosen)}
              />
            ))}
          </ul>
        ))}
    </section>
  );
}

/** A department lead's own section: requirements, C-04 updates, hybrid heritage search, and FR-86 publishing. */
export function SectionWorkspaceScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const now = useNow();
  const queryClient = useQueryClient();

  const { data: workspace } = useSuspenseQuery({
    queryKey: ["my-section", tenderId],
    queryFn: () => api.mySection({ tenderId }),
  });

  const publishMutation = useMutation({
    mutationFn: (publishable: boolean) => api.setSectionPublishable({ tenderId, publishable }),
    onSuccess: (updated) => {
      queryClient.setQueryData(["my-section", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    },
  });

  const live = workspace.requirements.filter((r) => r.superseded === null);
  const supersededCount = workspace.requirements.length - live.length;
  const lines = new Map(workspace.readiness.lines.map((l) => [l.req_id, l]));
  const deadline = workspace.tender.confirmed?.deadline ?? null;
  const today = tenderToday(now, deadline?.tz);
  const isPublished =
    workspace.section.status === "published" ||
    workspace.section.status === "with_authority" ||
    workspace.section.status === "reviewed";

  return (
    <div className="flex flex-col gap-4">
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <p className="text-ink-2 text-sm">{workspace.tender.title}</p>
          <h1 className="font-semibold text-2xl">
            {t("workspace.title", { section: t(`department.${workspace.section.department}`) })}
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
            {t(`sectionStatus.${workspace.section.status}`)}
            <VerdictChip score={workspace.readiness.score} blocked={workspace.readiness.gate_open > 0} />
            {supersededCount > 0 && (
              <span className="text-xs">
                {t("workspace.supersededCount", { n: formatCount(supersededCount, lng) })}
              </span>
            )}
          </p>
        </div>
        <div className="flex flex-col items-start gap-1 border border-rule-strong bg-sheet px-3 py-2 text-xs sm:items-end">
          <span className="flex items-center gap-1.5 font-semibold text-ink">
            <LockIcon />
            {isPublished ? t("workspace.publishedToWorkPack") : t("workspace.privateOnPc")}
          </span>
          <Button disabled={publishMutation.isPending} onClick={() => publishMutation.mutate(!isPublished)}>
            {isPublished ? t("workspace.unpublishButton") : t("workspace.publishButton")}
          </Button>
        </div>
      </header>
      <Countdown deadline={deadline} userZone={session.time_zone} />
      <section aria-labelledby="requirements-title" className="border border-rule-strong bg-sheet px-4 pt-3">
        <h2 id="requirements-title" className="font-semibold text-lg">
          {t("workspace.requirements")}
        </h2>
        {live.length === 0 ? (
          <p className="py-3 text-ink-2 text-sm">{t("workspace.none")}</p>
        ) : (
          <ul>
            {live.map((r) => (
              <RequirementRow
                key={r.req_id}
                tenderId={tenderId}
                requirement={r}
                line={lines.get(r.req_id)}
                workspace={workspace}
                today={today}
              />
            ))}
          </ul>
        )}
      </section>
      <HeritageSearchPanel tenderId={tenderId} liveRequirements={live} />
    </div>
  );
}
