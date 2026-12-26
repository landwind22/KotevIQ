import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  ModeBStatus,
  OnlineDraftPreview,
  OnlineDraftReason,
  OnlineDraftResult,
  ReqId,
  TenderId,
} from "../../bindings/schema";
import { copyText } from "../clipboard";
import { useApi } from "../core";
import { asLanguage, formatCount } from "../i18n/format";
import { Button } from "./button";
import { Chip, type ChipLook } from "./chip";
import { CheckboxField, Field, SelectInput, TextArea, TextInput } from "./field";
import { AlertIcon, BlockedIcon, ExternalIcon, GoIcon, LockIcon } from "./icons";
import { InlineAlert, StatusRegion } from "./notice";
import { Panel } from "./panel";
import { ScrollFrame } from "./scroll";

type CopyState = "idle" | "done" | "failed";

interface DraftTargetRequirement {
  req_id: ReqId;
  clause_ref: string | null;
  page: number;
}

/** Every state a build that has Mode B can be in. A standard build has none and shows none. */
export const MODE_B_LOOK: Record<Exclude<ModeBStatus["readiness"], "not_in_this_build">, ChipLook> = {
  ready: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  locked_mode_a: { icon: LockIcon, className: "text-ink-2 bg-paper border-rule-strong" },
  unconfigured: { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" },
  unverified: { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" },
  missing_api_key: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
};

function PreviewConfirmationBox({
  preview,
  confirmed,
  onConfirmedChange,
  busy,
  onGenerate,
}: {
  preview: OnlineDraftPreview;
  confirmed: boolean;
  onConfirmedChange: (checked: boolean) => void;
  busy: boolean;
  onGenerate: () => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const blocked = preview.blocked_reason !== null;
  return (
    <div className="flex flex-col gap-3 border border-rule-strong bg-paper p-3 text-xs">
      <h3 className="font-semibold text-sm">{t("modeB.previewTitle")}</h3>
      <p className="text-ink-2">
        {t("modeB.previewMeta", {
          redactions: formatCount(preview.redactions, lng),
          hash: preview.excerpt_hash.slice(0, 12),
          provider: preview.provider_name ?? "—",
          model: preview.model ?? "—",
        })}
      </p>
      <ScrollFrame label={t("modeB.previewTitle")} className="max-h-48 border border-rule bg-sheet">
        <pre className="whitespace-pre-wrap p-2.5 font-mono text-xs">{preview.redacted_excerpt}</pre>
      </ScrollFrame>
      {preview.blocked_reason && <InlineAlert message={t(`modeB.blocked.${preview.blocked_reason}`)} />}
      {!blocked && (
        <div className="flex flex-col gap-2">
          <CheckboxField label={t("modeB.confirmCheckbox")} checked={confirmed} onChange={onConfirmedChange} />
          <div>
            <Button type="button" disabled={!confirmed || busy} onClick={onGenerate}>
              <ExternalIcon />
              {t("modeB.generateButton")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

function GeneratedDraftCard({
  result,
  copied,
  onCopy,
}: {
  result: OnlineDraftResult;
  copied: CopyState;
  onCopy: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-2.5 border-2 border-ext bg-ext-wash p-3 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="font-semibold text-sm">{t("modeB.resultTitle")}</h3>
          <Chip wrap look={{ icon: ExternalIcon, className: "text-ext bg-sheet border-ext" }}>
            {t("modeB.resultBadge")}
          </Chip>
        </div>
        <Button type="button" onClick={onCopy}>
          {t("modeB.copyButton")}
        </Button>
      </div>
      <p className="text-ink-2 text-xs">
        {t("modeB.resultProvenance", {
          provider: result.provider_name,
          model: result.model,
          hash: result.excerpt_hash.slice(0, 12),
        })}
      </p>
      <p className="whitespace-pre-wrap border border-rule bg-sheet p-3 text-sm">{result.draft_text}</p>
      <p className="text-ink-2 text-xs">{t("modeB.resultWarning")}</p>
      {result.caveats.length > 0 && (
        <ul className="list-disc pl-5 text-ink-2 text-xs">
          {result.caveats.map((caveat) => (
            <li key={caveat}>{caveat}</li>
          ))}
        </ul>
      )}
      {result.suggestion_id && <p className="font-medium text-ext text-xs">{t("modeB.queuedNotice")}</p>}
      <StatusRegion tone="go" message={copied === "done" ? t("modeB.copiedNotice") : null} />
      <InlineAlert message={copied === "failed" ? t("modeB.copyFailed") : null} />
    </div>
  );
}

interface OnlineDraftProps {
  tenderId: TenderId;
  requirements: readonly DraftTargetRequirement[];
  defaultReqId?: ReqId | undefined;
  saveAsSuggestion: boolean;
}

/** Shown only in a build that has Mode B (C-13). */
export function OnlineDraftPanel(props: OnlineDraftProps) {
  const api = useApi();
  const { data: modeB } = useQuery({ queryKey: ["mode-b-status"], queryFn: () => api.modeBStatus() });
  if (!modeB || modeB.readiness === "not_in_this_build") return null;
  return <OnlineDraftAssistant {...props} readiness={modeB.readiness} />;
}

function OnlineDraftAssistant({
  tenderId,
  requirements,
  defaultReqId,
  saveAsSuggestion,
  readiness,
}: OnlineDraftProps & { readiness: keyof typeof MODE_B_LOOK }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();

  const [userSelectedReqId, setUserSelectedReqId] = useState<ReqId | null>(null);
  const validDefault = defaultReqId && requirements.some((r) => r.req_id === defaultReqId) ? defaultReqId : undefined;
  const effectiveReqId =
    userSelectedReqId && requirements.some((r) => r.req_id === userSelectedReqId)
      ? userSelectedReqId
      : (validDefault ?? requirements[0]?.req_id);
  const [reason, setReason] = useState<OnlineDraftReason>("insufficient_local");
  const [priorDraft, setPriorDraft] = useState("");
  const [guidance, setGuidance] = useState("");
  const [preview, setPreview] = useState<OnlineDraftPreview | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [result, setResult] = useState<OnlineDraftResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copied, setCopied] = useState<CopyState>("idle");

  const previewMutation = useMutation({
    mutationFn: () => {
      if (!effectiveReqId) throw new Error("no requirement selected");
      return api.previewOnlineDraft({
        tenderId,
        reqId: effectiveReqId,
        reason,
        priorDraft: priorDraft.trim() || null,
        guidance: guidance.trim() || null,
      });
    },
    onSuccess: (data) => {
      setErrorMsg(null);
      setPreview(data);
      setConfirmed(false);
      setResult(null);
      setCopied("idle");
    },
    onError: () => {
      setPreview(null);
      setErrorMsg(t("modeB.previewFailed"));
    },
  });

  const generateMutation = useMutation({
    mutationFn: () => {
      if (!preview) throw new Error("missing preview");
      return api.generateOnlineDraft({
        tenderId,
        reqId: preview.req_id,
        reason: preview.reason,
        redactedExcerpt: preview.redacted_excerpt,
        expectedExcerptHash: preview.excerpt_hash,
        redactions: preview.redactions,
        previewConfirmed: confirmed,
        saveAsSuggestion,
      });
    },
    onSuccess: (draft) => {
      setErrorMsg(null);
      setResult(draft);
      setPreview(null);
      setConfirmed(false);
      void queryClient.invalidateQueries({ queryKey: ["mode-b-status"] });
      void queryClient.invalidateQueries({ queryKey: ["operations", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["pilot-metrics", tenderId] });
      if (saveAsSuggestion) {
        void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
      }
    },
    onError: () => {
      setPreview(null);
      setConfirmed(false);
      setErrorMsg(t("modeB.generateFailed"));
    },
  });

  const submitPreview = (event: FormEvent) => {
    event.preventDefault();
    if (effectiveReqId) previewMutation.mutate();
  };

  const handleCopy = () => {
    if (!result) return;
    copyText(result.draft_text).then(
      () => setCopied("done"),
      () => setCopied("failed"),
    );
  };

  return (
    <Panel
      title={t("modeB.assistantTitle")}
      subtitle={t("modeB.assistantSubtitle")}
      headerAction={
        <Chip wrap look={MODE_B_LOOK[readiness]}>
          {t(`modeB.status.${readiness}`)}
        </Chip>
      }
    >
      {requirements.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("modeB.noRequirements")}</p>
      ) : (
        <div className="flex flex-col gap-4">
          <form onSubmit={submitPreview} className="flex flex-col gap-3">
            <div className="grid gap-3 md:grid-cols-2">
              <Field label={t("modeB.requirementLabel")}>
                <SelectInput
                  value={effectiveReqId ?? ""}
                  onChange={(e) => {
                    setUserSelectedReqId(e.target.value as ReqId);
                    setPreview(null);
                    setConfirmed(false);
                  }}
                >
                  {requirements.map((r) => (
                    <option key={r.req_id} value={r.req_id}>
                      {t("explain.clause", { clause: r.clause_ref ?? "?", page: formatCount(r.page, lng) })}
                    </option>
                  ))}
                </SelectInput>
              </Field>
              <Field label={t("modeB.reasonLabel")}>
                <SelectInput
                  value={reason}
                  onChange={(e) => {
                    setReason(e.target.value as OnlineDraftReason);
                    setPreview(null);
                    setConfirmed(false);
                  }}
                >
                  <option value="insufficient_local">{t("modeB.reason.insufficient_local")}</option>
                  <option value="outdated_local">{t("modeB.reason.outdated_local")}</option>
                  <option value="flawed_local">{t("modeB.reason.flawed_local")}</option>
                </SelectInput>
              </Field>
            </div>
            <Field label={t("modeB.priorDraftLabel")}>
              <TextArea
                rows={3}
                maxLength={4000}
                value={priorDraft}
                onChange={(e) => {
                  setPriorDraft(e.target.value);
                  setPreview(null);
                  setConfirmed(false);
                }}
                placeholder={t("modeB.priorDraftPlaceholder")}
              />
            </Field>
            <Field label={t("modeB.guidanceLabel")}>
              <TextInput
                type="text"
                maxLength={500}
                value={guidance}
                onChange={(e) => {
                  setGuidance(e.target.value);
                  setPreview(null);
                  setConfirmed(false);
                }}
                placeholder={t("modeB.guidancePlaceholder")}
              />
            </Field>
            <div>
              <Button type="submit" disabled={previewMutation.isPending}>
                {t("modeB.previewButton")}
              </Button>
            </div>
          </form>

          <InlineAlert message={errorMsg} />

          {preview && (
            <PreviewConfirmationBox
              preview={preview}
              confirmed={confirmed}
              onConfirmedChange={setConfirmed}
              busy={generateMutation.isPending}
              onGenerate={() => generateMutation.mutate()}
            />
          )}

          {result && <GeneratedDraftCard result={result} copied={copied} onCopy={handleCopy} />}
        </div>
      )}
    </Panel>
  );
}
