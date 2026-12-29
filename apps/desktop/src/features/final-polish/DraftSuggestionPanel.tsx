import { useMutation, useMutationState, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { TFunction } from "i18next";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { AuthorityDesk, FinalPolish, ReqId, SuggestionDraft, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount } from "../../shared/i18n/format";
import { AskForOffer, OfferedFirst } from "../../shared/offers";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { Field, SelectInput } from "../../shared/ui/field";
import { AiDraftIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

type Requirement = AuthorityDesk["requirements"][number];
type SuggestionId = FinalPolish["suggestions"][number]["suggestion_id"];
type DraftGap = Extract<SuggestionDraft["outcome"], { result: "gap" }>;
type Finding = DraftGap["findings"][number];

/** Why there is no text, beyond the sentence that says so. */
function Gap({ gap, tenderId }: { gap: DraftGap; tenderId: TenderId }) {
  if (gap.reason === "no_matching_files") return <AskForOffer tenderId={tenderId} />;
  return <Findings findings={gap.findings} />;
}

/** A requirement that has one of these gets no second text, because both would go into the bid. */
const USABLE = new Set<FinalPolish["suggestions"][number]["state"]>([
  "accepted",
  "passed_checks",
  "source_not_ours",
  "source_held_back",
  "offer_held_back",
  "names_other_client",
  "source_gone",
]);

function failureText(t: TFunction, error: Error): string {
  const code = error instanceof CoreRefusal ? error.code : null;
  if (code === "unavailable") return t("polish.draft.unavailable");
  return t(code === "refused" ? "polish.draft.refused" : "polish.draft.failed");
}

function Findings({ findings }: { findings: readonly Finding[] }) {
  const { t } = useTranslation();
  if (findings.length === 0) return null;
  return (
    <ul className="max-w-[var(--prose-measure)] list-disc pl-5 text-sm">
      {findings.map((finding) => (
        <li key={`${finding.kind}:${finding.words ?? ""}`} className="break-words">
          {t(`polish.draft.finding.${finding.kind}`, { words: finding.words ?? "" })}
        </li>
      ))}
    </ul>
  );
}

function FilesNotUsed({ why, names }: { why: string; names: readonly string[] }) {
  if (names.length === 0) return null;
  return (
    <div className="max-w-[var(--prose-measure)] text-sm">
      <p>{why}</p>
      <ul className="list-disc pl-5">
        {names.map((name) => (
          <li key={name} className="break-words">
            {name}
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * Asks the model on this PC for one suggestion at a time (UC-08). It writes for minutes, so what it is doing and
 * what came of it are still here when the Authority comes back from another screen.
 */
export function DraftSuggestionPanel({
  tenderId,
  polish,
  requirements,
  onCheckAgain,
  shownId,
  onShow,
}: {
  tenderId: TenderId;
  polish: FinalPolish;
  requirements: readonly Requirement[];
  onCheckAgain: () => Promise<unknown>;
  /** The suggestion that the Authority is reading. */
  shownId: SuggestionId | null;
  onShow: (suggestionId: SuggestionId) => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const [chosenId, setChosenId] = useState<ReqId | null>(null);

  // Of its own: the screen also reads the suggestions by itself, and that must not take the button away.
  const check = useMutation({ mutationFn: onCheckAgain });
  const mutationKey = ["draft-suggestion", tenderId];
  const draft = useMutation({
    mutationKey,
    mutationFn: (wanted: Requirement) => api.draftSuggestion({ tenderId, reqId: wanted.req_id }),
    onSuccess: ({ polish: updated }) => showReply(queryClient, ["final-polish", tenderId], updated),
  });
  const last = useMutationState({
    filters: { mutationKey },
    select: ({ state }) => ({
      status: state.status,
      error: state.error,
      outcome: (state.data as SuggestionDraft | undefined)?.outcome,
      leftOut: (state.data as SuggestionDraft | undefined)?.left_out ?? [],
      heldBack: (state.data as SuggestionDraft | undefined)?.held_back ?? [],
      heldOffers: (state.data as SuggestionDraft | undefined)?.held_offers ?? [],
      wanted: state.variables as Requirement | undefined,
    }),
  }).at(-1);

  const placeOf = (r: Requirement) =>
    r.clause_ref === null
      ? t("sourceViewer.pageOnly", { page: formatCount(r.page, lng) })
      : t("explain.clause", { clause: r.clause_ref, page: formatCount(r.page, lng) });
  const place = last?.wanted ? placeOf(last.wanted) : "";

  const covered = new Set(polish.suggestions.filter((item) => USABLE.has(item.state)).map((item) => item.req_id));
  const open = requirements.filter((r) => !covered.has(r.req_id));
  const chosen = open.find((r) => r.req_id === chosenId) ?? open[0];
  const running = last?.status === "pending";

  // It never takes the place of the one on show: the next press of "A" would accept a text that nobody read (C-10).
  const outcome = running ? undefined : last?.outcome;
  const ready =
    outcome?.result === "suggested"
      ? polish.suggestions.find((item) => item.suggestion_id === outcome.suggestion_id)
      : undefined;

  let notice: string | null = null;
  if (running) notice = t("polish.draft.running", { place });
  else if (last?.outcome?.result === "suggested") notice = t("polish.draft.ready", { place });
  else if (last?.outcome) notice = t(`polish.draft.gap.${last.outcome.reason}`, { place });

  return (
    <Panel title={t("polish.draft.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("polish.draft.body")}</p>
      {!polish.organisation_named && (
        <div className="flex flex-col">
          <p className="max-w-[var(--prose-measure)] text-sm">{t("polish.draft.notNamed")}</p>
          <Link
            to="/organisation"
            className="inline-flex min-h-[var(--control-min-h)] w-fit items-center font-medium text-sm underline underline-offset-2"
          >
            {t("polish.draft.enterNames")}
          </Link>
        </div>
      )}
      {!polish.local_ai && (
        <>
          <p className="max-w-[var(--prose-measure)] text-sm">{t("polish.draft.notRunning")}</p>
          <Button onClick={() => check.mutate()} disabled={check.isPending}>
            {t("polish.draft.checkAgain")}
          </Button>
        </>
      )}
      {polish.local_ai && chosen === undefined && <p className="text-sm">{t("polish.draft.noneLeft")}</p>}
      {polish.local_ai && chosen !== undefined && (
        <form
          className="flex flex-col items-start gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (!running) draft.mutate(chosen);
          }}
        >
          <Field label={t("polish.draft.requirement")}>
            <SelectInput value={chosen.req_id} onChange={(event) => setChosenId(event.target.value as ReqId)}>
              {open.map((r) => (
                <option key={r.req_id} value={r.req_id}>
                  {placeOf(r)}
                </option>
              ))}
            </SelectInput>
          </Field>
          <blockquote className="max-w-[var(--prose-measure)] border-rule-strong border-l-2 pl-3 text-sm">
            {chosen.quote}
          </blockquote>
          <OfferedFirst tenderId={tenderId} reqId={chosen.req_id} />
          <Button type="submit" disabled={running}>
            <AiDraftIcon />
            {t("polish.draft.button")}
          </Button>
        </form>
      )}
      <StatusRegion message={notice} />
      {ready !== undefined && ready.suggestion_id !== shownId && (
        <Button onClick={() => onShow(ready.suggestion_id)}>{t("polish.draft.show")}</Button>
      )}
      {!running && last?.outcome?.result === "gap" && <Gap gap={last.outcome} tenderId={tenderId} />}
      {!running && last !== undefined && (
        <>
          <FilesNotUsed why={t("polish.draft.leftOut")} names={last.leftOut} />
          <FilesNotUsed why={t("polish.draft.heldBack")} names={last.heldBack} />
          <FilesNotUsed why={t("polish.draft.heldOffers")} names={last.heldOffers} />
        </>
      )}
      <InlineAlert message={last?.error ? failureText(t, last.error) : null} />
    </Panel>
  );
}
