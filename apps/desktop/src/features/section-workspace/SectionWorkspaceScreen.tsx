import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { type FormEvent, Fragment, startTransition, useId, useRef, useState } from "react";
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
  SectionId,
  SectionWorkspace,
  Sha256Hex,
  TenderId,
} from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatPlainDate, tenderToday } from "../../shared/i18n/format";
import { InAppAlerts } from "../../shared/in-app-alerts";
import { AskedForButton, isBeforeSubmission, isOpenItem } from "../../shared/missing-items";
import { ProvenSetPanel } from "../../shared/proven-set";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { Expiry } from "../../shared/ui/expiry";
import { Field, FileInput, SelectInput, TextInput } from "../../shared/ui/field";
import {
  AlertIcon,
  BlockedIcon,
  ExternalIcon,
  GoIcon,
  LockIcon,
  SearchIcon,
  UnscoredIcon,
} from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { MaterialItem } from "../../shared/ui/material";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { OnlineDraftPanel } from "../../shared/ui/OnlineDraftPanel";
import { Panel } from "../../shared/ui/panel";
import { REQUIREMENT_STATUS_LOOK } from "../../shared/ui/requirement-status";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { fileToBase64, SectionVersionsTable } from "../../shared/ui/workpack-drafts";
import { ReleaseReviewPanel } from "./ReleaseReviewPanel";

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
    <form onSubmit={submit} className="flex flex-col gap-3 border border-rule bg-paper p-3 text-xs">
      <div className="flex flex-wrap items-end gap-3">
        <Field label={t("workspace.missingBriefLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            surface="paper"
            type="text"
            required
            maxLength={180}
            value={brief}
            onChange={(e) => setBrief(stripControlChars(e.target.value))}
            placeholder={t("workspace.missingBriefPlaceholder")}
          />
        </Field>
        <Field label={t("workspace.missingDueLabel")}>
          <TextInput surface="paper" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
        </Field>
        <Button type="submit" disabled={logMutation.isPending || stripControlChars(brief).trim().length === 0}>
          {t("workspace.missingSubmit")}
        </Button>
      </div>
      <InlineAlert message={errorMsg} />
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

/**
 * Picks a status and saves it on request. A select that saved on every change would write each
 * status a keyboard passes on the way to the one meant (WCAG 3.2.2).
 */
function StatusEditor({
  clause,
  status,
  disabled,
  refusedBy,
  onSave,
}: {
  clause: string;
  status: RequirementStatus;
  disabled: boolean;
  refusedBy: string | undefined;
  onSave: (next: RequirementStatus) => void;
}) {
  const { t } = useTranslation();
  const statusId = useId();
  // Until someone picks, the editor shows the core's status, so a change that arrives by sync shows too.
  const [picked, setPicked] = useState<RequirementStatus | null>(null);
  const next = picked ?? status;
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        onSave(next);
      }}
      className="flex flex-wrap items-center gap-2 border border-rule bg-paper px-3 py-2 text-xs"
    >
      <label htmlFor={statusId} className="font-medium text-ink-2">
        {t("workspace.statusLabel")}
      </label>
      <SelectInput
        id={statusId}
        surface="paper"
        aria-label={`${t("workspace.statusLabel")} — ${clause}`}
        aria-describedby={refusedBy}
        aria-invalid={refusedBy !== undefined}
        value={next}
        onChange={(e) => setPicked(e.target.value as RequirementStatus)}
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
      </SelectInput>
      <Button type="submit" disabled={disabled || next === status}>
        {t("workspace.saveStatus")}
      </Button>
    </form>
  );
}

function RequirementNotices({
  blocks,
  reason,
  statusError,
  statusErrorId,
  missingLogged,
}: {
  blocks: boolean;
  reason: ScoreLine["reason"] | null;
  statusError: string | null;
  statusErrorId: string;
  missingLogged: boolean;
}) {
  const { t } = useTranslation();
  return (
    <>
      <InlineAlert id={statusErrorId} message={statusError} />
      <StatusRegion tone="go" message={missingLogged ? t("workspace.missingLogged") : null} />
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

/** What is missing for one requirement: the open item, and what the Authority waived. */
function OwnMissingItems({
  workspace,
  requirement,
  today,
  onOutcome,
}: {
  workspace: SectionWorkspace;
  requirement: Requirement;
  today: PlainDate;
  onOutcome: (failure: string | null) => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const items = workspace.missing_items
    .filter((item) => item.req_id === requirement.req_id)
    .filter((item) => item.status !== "resolved");
  if (items.length === 0) return null;
  const detail = (item: (typeof items)[number]) => {
    if (item.status === "waived") return t("explain.authorityReason", { reason: item.reason });
    if (item.due_date === null) return null;
    const date = formatPlainDate(item.due_date, lng);
    return t(item.due_date < today ? "bucket.overdue" : "bucket.due", { date });
  };
  return (
    <ul className="flex flex-col gap-2 text-sm">
      {items.map((item) => (
        <li key={item.item_id} className="flex flex-wrap items-center gap-x-3 gap-y-2 border border-rule bg-paper p-3">
          <p>
            <span className="font-medium">{item.brief}</span>
            <span className="text-ink-2">
              {", "}
              {[t(`missingStatus.${item.status}`), detail(item)].filter((part) => part !== null).join(", ")}
            </span>
          </p>
          {isOpenItem(item) && isBeforeSubmission(workspace.tender.status) && (
            <AskedForButton tenderId={workspace.tender.tender_id} item={item} onOutcome={onOutcome} />
          )}
        </li>
      ))}
    </ul>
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
  const { t, i18n } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [statusError, setStatusError] = useState<string | null>(null);
  const statusErrorId = useId();
  const statusToggle = useRef<HTMLButtonElement>(null);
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
      // The editor closes with the focus inside it, so the focus goes back to what opened it.
      statusToggle.current?.focus();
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
    page: formatCount(requirement.page, asLanguage(i18n.language)),
    document: doc?.file_name ?? t("workspace.unknownDocument"),
  });
  const material = workspace.material.filter((m) => m.req_id === requirement.req_id);
  const blocks = line?.blocks_gate === true;
  const reason = line && QUALIFIES_A_MET_CLAIM[line.reason] ? line.reason : null;

  return (
    <li
      className={`flex flex-col gap-2 border-rule border-b py-3 last:border-b-0 ${
        blocks ? "-mx-4 bg-nogo-wash px-4" : ""
      }`}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Chip wrap look={REQUIREMENT_STATUS_LOOK[requirement.status]}>
          {t(`requirementStatus.${requirement.status}`)}
        </Chip>
        {requirement.pass_fail && (
          <span className="font-semibold text-ink text-xs tracking-wide">{t("workspace.passFail")}</span>
        )}
        <SourceClauseButton docId={requirement.doc_id} page={requirement.page} label={sourceLabel} />
        {ownsRequirement && (
          <div className="ml-auto flex flex-wrap items-center gap-2">
            <Button
              ref={statusToggle}
              aria-expanded={editingStatus}
              onClick={() => {
                setStatusError(null);
                setEditingStatus((prev) => !prev);
              }}
            >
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
          refusedBy={statusError === null ? undefined : statusErrorId}
          onSave={(next) => statusMutation.mutate(next)}
        />
      )}

      <RequirementNotices
        blocks={blocks}
        reason={reason}
        statusError={statusError}
        statusErrorId={statusErrorId}
        missingLogged={missingLogged}
      />

      <p className="max-w-[var(--prose-measure)]">{requirement.quote}</p>

      <EvidenceSummary requirement={requirement} today={today} />

      <OwnMissingItems workspace={workspace} requirement={requirement} today={today} onOutcome={setStatusError} />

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
        <div className="flex flex-col gap-1">
          <h3 className="font-semibold text-ink-2 text-xs">{t("workspace.material")}</h3>
          <ul className="flex flex-col gap-1">
            {material.map((m) => (
              <MaterialItem key={`${m.origin}:${m.title}`} item={m} />
            ))}
          </ul>
        </div>
      )}
    </li>
  );
}

const OWNERSHIP_LOOK: Record<HeritageHit["ownership"], ChipLook> = {
  ours: { icon: GoIcon, className: "border-go bg-go-wash text-go" },
  not_ours: { icon: AlertIcon, className: "border-mid bg-mid-wash text-mid" },
  unknown: { icon: UnscoredIcon, className: "border-rule-strong border-dashed text-ink-2" },
};

function HeritageHitRow({
  hit,
  targetReqId,
  busy,
  ratingBusy,
  onAttach,
  onRate,
}: {
  hit: HeritageHit;
  targetReqId: ReqId | null;
  busy: boolean;
  ratingBusy: boolean;
  onAttach: (hit: HeritageHit) => void;
  onRate: (hit: HeritageHit, useful: boolean, forgotten: boolean) => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const OwnershipIcon = OWNERSHIP_LOOK[hit.ownership].icon;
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
            className={`inline-flex items-center gap-1 rounded-sm border px-1.5 py-0.5 font-semibold text-xs ${OWNERSHIP_LOOK[hit.ownership].className}`}
          >
            <OwnershipIcon />
            {t(`workspace.ownership.${hit.ownership}`)}
          </span>
          {hit.stale && (
            <span className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
              <AlertIcon />
              {t("material.stale")}
            </span>
          )}
          <span className="font-semibold text-xs">
            {t("workspace.heritageRrf", { score: formatCount(Math.floor(hit.rrf_score_bp / 100), lng) })}
          </span>
        </div>
        {targetReqId !== null && (
          <Button disabled={busy} onClick={() => onAttach(hit)}>
            {t("workspace.attachButton")}
          </Button>
        )}
      </div>
      <p className="font-semibold">{hit.title}</p>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{hit.excerpt}</p>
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
      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Button
          type="button"
          disabled={ratingBusy}
          aria-pressed={hit.rated_useful === true && hit.rated_forgotten === true}
          onClick={() => onRate(hit, true, true)}
        >
          {t("workspace.rateUsefulForgotten")}
        </Button>
        <Button
          type="button"
          disabled={ratingBusy}
          aria-pressed={hit.rated_useful === true && hit.rated_forgotten === false}
          onClick={() => onRate(hit, true, false)}
        >
          {t("workspace.rateUsefulKnown")}
        </Button>
        <Button
          type="button"
          disabled={ratingBusy}
          aria-pressed={hit.rated_useful === false}
          onClick={() => onRate(hit, false, false)}
        >
          {t("workspace.rateNotUseful")}
        </Button>
      </div>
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
    <form onSubmit={submit} className="flex flex-col gap-3 border-rule border-t pt-3 text-xs">
      <h3 className="font-semibold text-ink text-sm">{t("workspace.localFileTitle")}</h3>
      <div className="flex flex-wrap items-end gap-3">
        <Field label={t("workspace.localFileLabel")} hint={t("workspace.localFileHint")}>
          <FileInput ref={fileInputRef} onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
        </Field>
        <Field label={t("workspace.localFileForm")}>
          <SelectInput value={form} onChange={(e) => setForm(e.target.value as EvidenceForm)}>
            <option value="whole_file">{t("evidenceForm.whole_file")}</option>
            <option value="extract">{t("evidenceForm.extract")}</option>
          </SelectInput>
        </Field>
        <Field label={t("workspace.localFileDocDate")}>
          <TextInput type="date" value={docDate} onChange={(e) => setDocDate(e.target.value)} />
        </Field>
        <Field label={t("workspace.localFileExpires")}>
          <TextInput type="date" value={expiresOn} onChange={(e) => setExpiresOn(e.target.value)} />
        </Field>
        <Button type="submit" disabled={file === null || fileMutation.isPending}>
          {t("workspace.localFileSubmit")}
        </Button>
      </div>
      <InlineAlert message={errorMsg} />
    </form>
  );
}

function HeritageSearchPanel({
  tenderId,
  sectionId,
  sectionKey,
  ownedRequirements,
}: {
  tenderId: TenderId;
  sectionId: SectionId;
  sectionKey: readonly unknown[];
  ownedRequirements: readonly Requirement[];
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const queryClient = useQueryClient();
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

  const rateMutation = useMutation({
    mutationFn: ({ hit, useful, forgotten }: { hit: HeritageHit; useful: boolean; forgotten: boolean }) =>
      api.rateHeritageMatch({ tenderId, sectionId, contentHash: hit.content_hash, useful, forgotten }),
    onSuccess: () => {
      setAttachError(null);
      setNotice(t("workspace.ratedNotice"));
      void queryClient.invalidateQueries({ queryKey: ["heritage-search", session.key_id, tenderId, submittedQuery] });
      void queryClient.invalidateQueries({ queryKey: ["pilot-metrics", tenderId] });
    },
    onError: () => {
      setNotice(null);
      setAttachError(t("workspace.rateFailed"));
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setSubmittedQuery(stripControlChars(input).trim());
  };

  return (
    <Panel title={t("workspace.heritageTitle")}>
      <form onSubmit={submit} className="flex flex-wrap items-end gap-3">
        <Field label={t("workspace.heritageLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            type="search"
            maxLength={200}
            value={input}
            onChange={(e) => setInput(stripControlChars(e.target.value))}
            placeholder={t("workspace.heritagePlaceholder")}
            className="w-full"
          />
        </Field>
        {ownedRequirements.length > 0 && (
          <Field label={t("workspace.targetRequirement")}>
            <SelectInput value={effectiveTarget ?? ""} onChange={(e) => setTargetReqId(e.target.value as ReqId)}>
              {ownedRequirements.map((r) => (
                <option key={r.req_id} value={r.req_id}>
                  {t("explain.clause", { clause: r.clause_ref ?? "?", page: formatCount(r.page, lng) })}
                </option>
              ))}
            </SelectInput>
          </Field>
        )}
        <Button type="submit">
          <SearchIcon />
          {t("workspace.heritageSubmit")}
        </Button>
      </form>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={attachError ?? (searchFailed ? t("workspace.heritageError") : null)} />
      {searchResult?.hits.some((hit) => hit.ownership === "unknown") && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("workspace.ownershipUnknown")}</p>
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
                ratingBusy={rateMutation.isPending}
                onAttach={(chosen) => attachMutation.mutate(chosen)}
                onRate={(chosen, useful, forgotten) => rateMutation.mutate({ hit: chosen, useful, forgotten })}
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
    </Panel>
  );
}

function WorkpackDraftsPanel({
  tenderId,
  sectionKey,
  workspace,
  isPublished,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  workspace: SectionWorkspace;
  isPublished: boolean;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  // While a release stands the core takes no new draft (UC-10).
  const released = workspace.tender.status === "approved";
  const open = isPublished && !released;

  const publishDraftMutation = useMutation({
    mutationFn: async (chosen: File) => {
      const contentBase64 = await fileToBase64(chosen);
      return api.publishSectionVersion({ tenderId, sectionId: workspace.section.section_id, contentBase64 });
    },
    onSuccess: (updated) => {
      setErrorMsg(null);
      setFile(null);
      if (inputRef.current) inputRef.current.value = "";
      queryClient.setQueryData(sectionKey, updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["workpacks"] });
      const latest = updated.section.versions.at(-1);
      if (latest) {
        setNotice(
          t("workpack.draftPublished", {
            seq: formatCount(latest.seq, lng),
            hash: latest.version_id.slice(0, 12),
          }),
        );
      }
    },
    onError: (error) => {
      setNotice(null);
      if (error instanceof CoreRefusal && error.code === "not_allowed") {
        setErrorMsg(t("workpack.draftPrivateBlocked"));
      } else if (error instanceof Error && error.message === "draft_size_out_of_range") {
        setErrorMsg(t("workpack.draftTooLarge"));
      } else {
        setErrorMsg(t("workpack.draftPublishFailed"));
      }
    },
  });

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (file !== null) publishDraftMutation.mutate(file);
  };

  return (
    <Panel title={t("workpack.draftsTitle")} subtitle={t("workpack.draftsSubtitle")}>
      <form onSubmit={handleSubmit} className="flex flex-wrap items-end gap-3 text-xs">
        <Field label={t("workpack.uploadFileLabel")}>
          <FileInput
            ref={inputRef}
            disabled={!open || publishDraftMutation.isPending}
            onChange={(e) => setFile(e.target.files?.[0] ?? null)}
          />
        </Field>
        <Button type="submit" disabled={!open || file === null || publishDraftMutation.isPending}>
          {publishDraftMutation.isPending ? t("workpack.publishing") : t("workpack.publishDraftButton")}
        </Button>
      </form>
      {!open && (
        <p className="text-ink-2 text-xs">
          {t(released ? "releaseReview.draftsLocked" : "workpack.draftPrivateBlocked")}
        </p>
      )}
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
      <div className="flex flex-col gap-2 border-rule border-t pt-3">
        <h3 className="font-semibold text-sm">{t("workpack.versionsHeading")}</h3>
        <SectionVersionsTable tenderId={tenderId} versions={workspace.section.versions} />
      </div>
    </Panel>
  );
}

type StatusFilter = "all" | "open" | "met";

/** Met with expired evidence still blocks its gate, so the score decides and not the status alone. */
const isDone = (requirement: Requirement, line: ScoreLine | undefined) =>
  line ? line.score === "full" : requirement.status === "met";

/** A section this short is read at a glance, without a filter. */
const SHORT_LIST = 10;

function RequirementsPanel({
  tenderId,
  sectionKey,
  workspace,
  requirements,
  today,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  workspace: SectionWorkspace;
  requirements: Requirement[];
  today: PlainDate;
}) {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  // The statuses as they were when the filter was chosen, so that a requirement someone just answered
  // does not vanish from under them.
  const [filter, setFilter] = useState<{ show: StatusFilter; met: ReadonlySet<ReqId> }>({
    show: "all",
    met: new Set(),
  });
  const lines = new Map(workspace.readiness.lines.map((l) => [l.req_id, l]));
  const needle = search.trim().toLowerCase();
  const matching = requirements.filter((r) => {
    if (filter.show !== "all" && filter.met.has(r.req_id) !== (filter.show === "met")) return false;
    return `${r.clause_ref ?? ""} ${r.quote}`.toLowerCase().includes(needle);
  });
  const list = useFirstRows(matching, { filter: `${filter.show}/${needle}` });
  if (requirements.length === 0) {
    return (
      <Panel title={t("workspace.requirements")}>
        <p className="text-ink-2 text-sm">{t("workspace.none")}</p>
      </Panel>
    );
  }
  const choose = (show: StatusFilter) =>
    setFilter({ show, met: new Set(requirements.filter((r) => isDone(r, lines.get(r.req_id))).map((r) => r.req_id)) });
  return (
    <Panel title={t("workspace.requirements")}>
      {requirements.length > SHORT_LIST && (
        <div className="flex flex-wrap items-end gap-3">
          <Field label={t("workspace.filterLabel")}>
            <SelectInput value={filter.show} onChange={(event) => choose(event.target.value as StatusFilter)}>
              <option value="all">{t("workspace.filterAll")}</option>
              <option value="open">{t("workspace.filterOpen")}</option>
              <option value="met">{t("workspace.filterMet")}</option>
            </SelectInput>
          </Field>
          <Field label={t("workspace.search")} className="min-w-[min(100%,13rem)] flex-1">
            <TextInput
              type="search"
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              className="w-full"
            />
          </Field>
        </div>
      )}
      {matching.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("workspace.noMatches")}</p>
      ) : (
        <ul>
          {list.rows.map((r) => (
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
      <MoreRows list={list} />
    </Panel>
  );
}

/** The key holder's own section, or what to do when nobody has given them one. */
export function SectionWorkspaceScreen({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const { data: list } = useSuspenseQuery({ queryKey: ["workpacks"], queryFn: () => api.listWorkpacks() });
  const tender = list.workpacks.find((wp) => wp.tender_id === tenderId);
  if (tender?.my_departments.length !== 0) return <OwnSection tenderId={tenderId} />;
  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-col gap-1">
        <h1 className="font-semibold text-2xl leading-tight">{t("workspace.noSection.title")}</h1>
        <p className="text-ink-2 text-sm">{tender.title}</p>
      </header>
      <p className="max-w-[var(--prose-measure)] text-sm">{t("workspace.noSection.body")}</p>
    </div>
  );
}

/** One section at a time: requirements, C-04 updates, hybrid heritage search, and FR-86 publishing. */
function OwnSection({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const now = useNow();
  const queryClient = useQueryClient();
  const [publishError, setPublishError] = useState<string | null>(null);
  const [chosen, setChosen] = useState<SectionId | null>(null);
  const switchId = useId();
  const sectionKey = ["my-section", session.key_id, tenderId, chosen] as const;

  const { data: workspace } = useSuspenseQuery({
    queryKey: sectionKey,
    queryFn: () => api.mySection({ tenderId, sectionId: chosen }),
  });
  const { data: alerts } = useSuspenseQuery({
    queryKey: ["my-in-app-alerts", session.key_id, tenderId],
    queryFn: () => api.myInAppAlerts({ tenderId }),
  });

  const sectionId = workspace.section.section_id;

  const publishMutation = useMutation({
    mutationFn: (publishable: boolean) => api.setSectionPublishable({ tenderId, sectionId, publishable }),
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
  const ownedLive = live.filter((r) => r.section_id === sectionId);
  const supersededCount = workspace.requirements.length - live.length;
  const deadline = workspace.tender.confirmed?.deadline ?? null;
  const today = tenderToday(now, deadline?.tz);
  const isPublished =
    workspace.section.status === "published" ||
    workspace.section.status === "with_authority" ||
    workspace.section.status === "reviewed";

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex min-w-0 flex-col gap-1">
          {workspace.my_sections.length > 1 && (
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <label htmlFor={switchId} className="font-medium text-ink-2">
                {t("workspace.switchLabel")}
              </label>
              <SelectInput
                id={switchId}
                surface="paper"
                value={sectionId}
                onChange={(e) => {
                  const next = e.target.value as SectionId;
                  setPublishError(null);
                  // The open section stays on show until the next one has loaded.
                  startTransition(() => setChosen(next));
                }}
              >
                {workspace.my_sections.map((own) => (
                  <option key={own.section_id} value={own.section_id}>
                    {t(`department.${own.department}`)}
                  </option>
                ))}
              </SelectInput>
            </div>
          )}
          <h1 className="font-semibold text-2xl leading-tight">
            {t("workspace.title", { section: t(`department.${workspace.section.department}`) })}
          </h1>
          <p className="text-ink-2 text-sm">{workspace.tender.title}</p>
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
            {t(`sectionStatus.${workspace.section.status}`)}
            <VerdictChip score={workspace.readiness.score} blocked={workspace.readiness.gate_open > 0} />
            {supersededCount > 0 && (
              <span className="text-xs">
                {t("workspace.supersededCount", { n: formatCount(supersededCount, lng) })}
              </span>
            )}
          </p>
        </div>
        <div className="flex flex-col items-start gap-2 border border-rule-strong bg-sheet px-3 py-2 text-xs sm:items-end">
          <span className="flex items-center gap-1.5 font-semibold text-ink">
            <LockIcon />
            {isPublished ? t("workspace.publishedToWorkPack") : t("workspace.privateOnPc")}
          </span>
          <Button disabled={publishMutation.isPending} onClick={() => publishMutation.mutate(!isPublished)}>
            {isPublished ? t("workspace.unpublishButton") : t("workspace.publishButton")}
          </Button>
          <InlineAlert message={publishError} />
        </div>
      </header>
      <Countdown deadline={deadline} userZone={session.time_zone} />
      {alerts.length > 0 && (
        <Panel title={t("workspace.alertsTitle")}>
          <InAppAlerts alerts={alerts} lng={lng} />
        </Panel>
      )}
      {!isPublished && (
        <div className="border border-mid bg-mid-wash px-3 py-2 text-ink text-xs">
          <p className="flex max-w-[var(--prose-measure)] items-center gap-2">
            <AlertIcon />
            <span>{t("workspace.privateEditBanner")}</span>
          </p>
        </div>
      )}
      {/* Nothing typed for one section may stay on show for the next. */}
      <Fragment key={sectionId}>
        <ReleaseReviewPanel tenderId={tenderId} sectionKey={sectionKey} workspace={workspace} />
        <RequirementsPanel
          tenderId={tenderId}
          sectionKey={sectionKey}
          workspace={workspace}
          requirements={live}
          today={today}
        />
        <WorkpackDraftsPanel
          tenderId={tenderId}
          sectionKey={sectionKey}
          workspace={workspace}
          isPublished={isPublished}
        />
        <HeritageSearchPanel
          tenderId={tenderId}
          sectionId={sectionId}
          sectionKey={sectionKey}
          ownedRequirements={ownedLive}
        />
        <OnlineDraftPanel tenderId={tenderId} requirements={ownedLive} saveAsSuggestion={false} />
      </Fragment>
      <ProvenSetPanel />
    </div>
  );
}
