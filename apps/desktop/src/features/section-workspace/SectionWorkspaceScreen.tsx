import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type {
  EvidenceForm,
  HeritageHit,
  PlainDate,
  ReqId,
  Requirement,
  RequirementStatus,
  ScoreLine,
  SectionWorkspace,
  Sha256Hex,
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

const MAX_EVIDENCE_FILE_BYTES = 100 * 1024 * 1024;

function stripControlChars(value: string): string {
  return value.replace(/\p{Cc}/gu, "");
}

async function sha256FileHex(file: File): Promise<Sha256Hex> {
  if (file.size > MAX_EVIDENCE_FILE_BYTES) throw new Error("file too large");
  const bytes = await file.arrayBuffer();
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  const hex = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
  return hex as Sha256Hex;
}

function MissingItemForm({
  tenderId,
  sectionKey,
  reqId,
  onDone,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  reqId: ReqId;
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [brief, setBrief] = useState("");
  const [dueDate, setDueDate] = useState("");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const logMutation = useMutation({
    mutationFn: () =>
      api.logMissingItem({
        tenderId,
        reqId,
        brief: stripControlChars(brief).trim(),
        dueDate: dueDate ? (dueDate as PlainDate) : null,
      }),
    onSuccess: (updated) => {
      setErrorMsg(null);
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      setBrief("");
      setDueDate("");
      onDone();
    },
    onError: (error) => {
      if (error instanceof CoreRefusal && error.code === "not_allowed") {
        setErrorMsg(t("workspace.privateEditRefused"));
      } else if (error instanceof CoreRefusal && error.code === "refused") {
        setErrorMsg(t("workspace.missingAlreadyOpen"));
      } else {
        setErrorMsg(t("workspace.missingFailed"));
      }
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (stripControlChars(brief).trim().length > 0) logMutation.mutate();
  };

  return (
    <form onSubmit={submit} className="mt-2 flex flex-col gap-2 border border-rule bg-paper p-3 text-xs">
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex min-w-56 flex-1 flex-col gap-1">
          <span className="font-medium text-ink">{t("workspace.missingBriefLabel")}</span>
          <input
            type="text"
            required
            maxLength={180}
            value={brief}
            onChange={(e) => setBrief(stripControlChars(e.target.value))}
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
        <Button type="submit" disabled={logMutation.isPending || stripControlChars(brief).trim().length === 0}>
          {t("workspace.missingSubmit")}
        </Button>
      </div>
      {errorMsg && (
        <p role="alert" className="inline-flex items-center gap-1.5 font-semibold text-nogo">
          <BlockedIcon />
          {errorMsg}
        </p>
      )}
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
  sectionKey,
  requirement,
  line,
  workspace,
  today,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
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
  const ownsRequirement = requirement.section_id === workspace.section.section_id;

  const statusMutation = useMutation({
    mutationFn: (status: RequirementStatus) =>
      api.updateRequirementStatus({ tenderId, reqId: requirement.req_id, status }),
    onSuccess: (updated) => {
      setStatusError(null);
      setEditingStatus(false);
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    },
    onError: (error, attemptedStatus) => {
      if (error instanceof CoreRefusal && error.code === "not_allowed") {
        setStatusError(t("workspace.privateEditRefused"));
      } else if (error instanceof CoreRefusal && error.code === "refused" && attemptedStatus === "met") {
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
        {ownsRequirement && (
          <div className="ml-auto flex flex-wrap items-center gap-2">
            <Button aria-expanded={editingStatus} onClick={() => setEditingStatus((prev) => !prev)}>
              {t("workspace.updateStatusToggle")}
            </Button>
            <Button aria-expanded={showMissingForm} onClick={() => setShowMissingForm((prev) => !prev)}>
              {t("workspace.logMissingToggle")}
            </Button>
          </div>
        )}
      </div>

      {editingStatus && ownsRequirement && (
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

      {showMissingForm && ownsRequirement && (
        <MissingItemForm
          tenderId={tenderId}
          sectionKey={sectionKey}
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

function LocalEvidenceForm({
  tenderId,
  sectionKey,
  targetReqId,
  onAttached,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  targetReqId: ReqId | null;
  onAttached: () => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [form, setForm] = useState<EvidenceForm>("whole_file");
  const [docDate, setDocDate] = useState("");
  const [expiresOn, setExpiresOn] = useState("");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const fileMutation = useMutation({
    mutationFn: async (chosen: File) => {
      if (targetReqId === null) throw new Error("no target requirement");
      const contentHash = await sha256FileHex(chosen);
      return api.attachEvidence({
        tenderId,
        reqId: targetReqId,
        contentHash,
        form,
        docDate: docDate ? (docDate as PlainDate) : null,
        expiresOn: expiresOn ? (expiresOn as PlainDate) : null,
      });
    },
    onSuccess: (updated) => {
      setErrorMsg(null);
      setFile(null);
      if (fileInputRef.current) fileInputRef.current.value = "";
      setDocDate("");
      setExpiresOn("");
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
      onAttached();
    },
    onError: (error) => {
      if (error instanceof CoreRefusal && error.code === "not_allowed") {
        setErrorMsg(t("workspace.privateEditRefused"));
      } else {
        setErrorMsg(t("workspace.attachFailed"));
      }
    },
  });

  if (targetReqId === null) return null;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (file !== null) fileMutation.mutate(file);
  };

  return (
    <form onSubmit={submit} className="mt-4 flex flex-col gap-2 border-rule border-t pt-3 text-xs">
      <p className="font-semibold text-ink">{t("workspace.localFileTitle")}</p>
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex flex-col gap-1">
          <span className="text-ink-2">{t("workspace.localFileLabel")}</span>
          <input
            ref={fileInputRef}
            type="file"
            onChange={(e) => setFile(e.target.files?.[0] ?? null)}
            className="text-xs file:mr-2 file:min-h-8 file:rounded-sm file:border file:border-rule-strong file:bg-paper file:px-2 file:text-ink"
          />
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-ink-2">{t("workspace.localFileForm")}</span>
          <select
            value={form}
            onChange={(e) => setForm(e.target.value as EvidenceForm)}
            className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-xs"
          >
            <option value="whole_file">{t("evidenceForm.whole_file")}</option>
            <option value="extract">{t("evidenceForm.extract")}</option>
          </select>
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-ink-2">{t("workspace.localFileDocDate")}</span>
          <input
            type="date"
            value={docDate}
            onChange={(e) => setDocDate(e.target.value)}
            className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-xs"
          />
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-ink-2">{t("workspace.localFileExpires")}</span>
          <input
            type="date"
            value={expiresOn}
            onChange={(e) => setExpiresOn(e.target.value)}
            className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-xs"
          />
        </label>
        <Button type="submit" disabled={file === null || fileMutation.isPending}>
          {t("workspace.localFileSubmit")}
        </Button>
      </div>
      {errorMsg && (
        <p role="alert" className="inline-flex items-center gap-1.5 font-semibold text-nogo">
          <BlockedIcon />
          {errorMsg}
        </p>
      )}
    </form>
  );
}

function HeritageSearchPanel({
  tenderId,
  sectionKey,
  ownedRequirements,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  ownedRequirements: readonly Requirement[];
}) {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const queryClient = useQueryClient();
  const headingId = useId();
  const [input, setInput] = useState("");
  const [submittedQuery, setSubmittedQuery] = useState("");
  const [targetReqId, setTargetReqId] = useState<ReqId | "">(ownedRequirements[0]?.req_id ?? "");
  const [notice, setNotice] = useState<string | null>(null);
  const [attachError, setAttachError] = useState<string | null>(null);

  const effectiveTarget =
    ownedRequirements.find((r) => r.req_id === targetReqId)?.req_id ?? ownedRequirements[0]?.req_id ?? null;

  const { data: searchResult, isError: searchFailed } = useQuery({
    queryKey: ["heritage-search", session.key_id, tenderId, submittedQuery],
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
      setAttachError(null);
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
      setNotice(t("workspace.attachedNotice"));
    },
    onError: (error) => {
      setNotice(null);
      if (error instanceof CoreRefusal && error.code === "not_allowed") {
        setAttachError(t("workspace.privateEditRefused"));
      } else {
        setAttachError(t("workspace.attachFailed"));
      }
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setSubmittedQuery(stripControlChars(input).trim());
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
            maxLength={200}
            value={input}
            onChange={(e) => setInput(stripControlChars(e.target.value))}
            placeholder={t("workspace.heritagePlaceholder")}
            className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
          />
        </label>
        {ownedRequirements.length > 0 && (
          <label className="flex flex-col gap-1 text-xs">
            <span className="text-ink-2">{t("workspace.targetRequirement")}</span>
            <select
              value={effectiveTarget ?? ""}
              onChange={(e) => setTargetReqId(e.target.value as ReqId)}
              className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
            >
              {ownedRequirements.map((r) => (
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
      {attachError && (
        <p
          role="alert"
          className="mb-3 inline-flex items-center gap-1.5 border border-nogo bg-nogo-wash px-3 py-1.5 font-semibold text-nogo text-xs"
        >
          <BlockedIcon />
          {attachError}
        </p>
      )}
      {searchFailed && (
        <p
          role="alert"
          className="mb-3 inline-flex items-center gap-1.5 border border-nogo bg-nogo-wash px-3 py-1.5 font-semibold text-nogo text-xs"
        >
          <BlockedIcon />
          {t("workspace.heritageError")}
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
      <LocalEvidenceForm
        tenderId={tenderId}
        sectionKey={sectionKey}
        targetReqId={effectiveTarget}
        onAttached={() => {
          setAttachError(null);
          setNotice(t("workspace.attachedNotice"));
        }}
      />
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
  const [publishError, setPublishError] = useState<string | null>(null);
  const sectionKey = ["my-section", session.key_id, tenderId] as const;

  const { data: workspace } = useSuspenseQuery({
    queryKey: sectionKey,
    queryFn: () => api.mySection({ tenderId }),
  });

  const publishMutation = useMutation({
    mutationFn: (publishable: boolean) => api.setSectionPublishable({ tenderId, publishable }),
    onSuccess: (updated) => {
      setPublishError(null);
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    },
    onError: () => {
      setPublishError(t("workspace.publishFailed"));
    },
  });

  const live = workspace.requirements.filter((r) => r.superseded === null);
  const ownedLive = live.filter((r) => r.section_id === workspace.section.section_id);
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
          {publishError && (
            <p role="alert" className="font-semibold text-nogo">
              {publishError}
            </p>
          )}
        </div>
      </header>
      <Countdown deadline={deadline} userZone={session.time_zone} />
      {!isPublished && (
        <p className="flex items-center gap-2 border border-mid bg-mid-wash px-3 py-2 text-ink text-xs">
          <AlertIcon />
          <span>{t("workspace.privateEditBanner")}</span>
        </p>
      )}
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
                sectionKey={sectionKey}
                requirement={r}
                line={lines.get(r.req_id)}
                workspace={workspace}
                today={today}
              />
            ))}
          </ul>
        )}
      </section>
      <HeritageSearchPanel tenderId={tenderId} sectionKey={sectionKey} ownedRequirements={ownedLive} />
    </div>
  );
}
