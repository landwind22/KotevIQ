import { useMutation, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import type { TFunction } from "i18next";
import { type ComponentProps, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { isAsked } from "../../bindings/gates";
import type { AuthorityDesk, FinalPolish, Suggestion, TenderId } from "../../bindings/schema";
import { ChangeTracePanel } from "../../shared/change-trace";
import { useApi, useSession } from "../../shared/core";
import { OpenDoubtsNotice } from "../../shared/doubts";
import {
  asLanguage,
  formatCount,
  formatFileSize,
  formatInstant,
  formatNames,
  formatPercent,
  formatPlainDate,
  formatRatio,
  type Language,
} from "../../shared/i18n/format";
import { LeadInputNote } from "../../shared/lead-input";
import { OffersForAuthority } from "../../shared/offers";
import { isSentBack, ReleaseAnswers, SentBackNotice } from "../../shared/release-reviews";
import { showReply } from "../../shared/reply";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { ConfirmButton } from "../../shared/ui/confirm";
import { SelectInput } from "../../shared/ui/field";
import {
  AiDraftIcon,
  AlertIcon,
  BlockedIcon,
  ExternalIcon,
  GoIcon,
  IntermediateIcon,
  LockIcon,
  NoGoIcon,
  UnscoredIcon,
} from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { OnlineDraftPanel } from "../../shared/ui/OnlineDraftPanel";
import { Panel } from "../../shared/ui/panel";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { DecisionForm } from "./DecisionForm";
import { DraftSuggestionPanel } from "./DraftSuggestionPanel";
import { useReasons } from "./use-reasons";

/** Suggestions are asked for, decided on and taken back until the bid is released. */
const BEFORE_RELEASE = new Set<FinalPolish["tender_status"]>(["draft", "open", "with_authority"]);

type QueueFilter = "all" | "passed_checks" | "failed_checks" | "accepted" | "rejected" | "released";

const STATE_LOOK: Record<Suggestion["state"], ChipLook> = {
  proposed: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong border-dashed" },
  passed_checks: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  failed_checks: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  accepted: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  rejected: { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" },
  released: { icon: LockIcon, className: "text-go bg-go-wash border-go border-2" },
  clause_replaced: { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" },
  found_wrong: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  source_not_ours: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  source_held_back: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  offer_held_back: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  names_other_client: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  source_gone: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
};

/** Why a suggestion that passed its checks cannot be accepted any more. */
const WHY_BLOCKED = {
  source_not_ours: "polish.sourceNotOurs",
  source_held_back: "polish.sourceHeldBack",
  offer_held_back: "polish.offerHeldBack",
  names_other_client: "polish.namesOtherClient",
  source_gone: "polish.sourceGone",
} as const;

const isBlocked = (state: Suggestion["state"]): state is keyof typeof WHY_BLOCKED => state in WHY_BLOCKED;

function blockedReason(t: TFunction, item: Suggestion): string {
  if (isBlocked(item.state)) return t(WHY_BLOCKED[item.state]);
  return item.refusal_reason ?? t("polish.noSources");
}

/** The bid is not released with an accepted text while one of these holds of it. */
const HOLDS_THE_RELEASE = new Set<Suggestion["lost_proof"]>([
  "source_held_back",
  "offer_held_back",
  "names_other_client",
]);

/** What a decision came to, and that the sources of an accepted text prove nothing any more. */
function StateChips({ item }: { item: Suggestion }) {
  const { t } = useTranslation();
  const states = item.lost_proof === null ? [item.state] : [item.state, item.lost_proof];
  return states.map((state) => (
    <Chip key={state} wrap look={STATE_LOOK[state]}>
      {t(`polish.state.${state}`)}
    </Chip>
  ));
}

/** The queue filter that shows a suggestion. One whose source is no proof is blocked too. */
const filterOf = ({ state }: Suggestion) => (isBlocked(state) || state === "found_wrong" ? "failed_checks" : state);

/** Why nobody can decide on a suggestion any more, whatever becomes of the bid. */
function whyOver(state: Suggestion["state"]) {
  if (state === "clause_replaced") return "polish.clauseReplaced";
  return state === "found_wrong" ? "polish.foundWrong" : null;
}

function canAccept(item: Suggestion): boolean {
  if (item.state !== "passed_checks" || item.decided !== null) return false;
  if (item.sources.length === 0 || item.checks === null) return false;
  return item.checks.freshness && item.checks.confidentiality && item.checks.consistency && item.checks.coverage;
}

function canReject(item: Suggestion): boolean {
  return item.decided === null && item.state !== "released" && whyOver(item.state) === null;
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  if (target.isContentEditable) return true;
  return target.closest('[role="dialog"], [role="alertdialog"]') !== null;
}

function stepSelection(visible: readonly Suggestion[], current: number, delta: number): string | null {
  if (visible.length === 0) return null;
  const target = visible[(current + delta + visible.length) % visible.length];
  return target?.suggestion_id ?? null;
}

function handlePolishShortcut(
  event: KeyboardEvent,
  ctx: {
    visible: readonly Suggestion[];
    activeIndex: number;
    active: Suggestion | null;
    select: (id: string) => void;
    decide: (accepted: boolean) => void;
    openSource: () => void;
  },
): void {
  if (event.metaKey || event.ctrlKey || event.altKey || isEditableTarget(event.target)) return;
  const key = event.key.toLowerCase();
  if (key === "j" || key === "k") {
    const nextId = stepSelection(ctx.visible, ctx.activeIndex, key === "j" ? 1 : -1);
    if (nextId) {
      event.preventDefault();
      ctx.select(nextId);
    }
    return;
  }
  if (!ctx.active) return;
  if (key === "a" || key === "r") {
    event.preventDefault();
    // A held key repeats, and each repeat would decide the next suggestion that no one has read (C-10).
    if (!event.repeat) ctx.decide(key === "a");
  } else if (key === "s") {
    event.preventDefault();
    ctx.openSource();
  }
}

function ChecksMatrix({ item, unreadDrafts }: { item: Suggestion; unreadDrafts: FinalPolish["unread_drafts"] }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const keys = ["freshness", "confidentiality", "consistency", "coverage"] as const;
  // The check ran on the draft, and the client was entered since.
  const namesAClient = [item.state, item.lost_proof].includes("names_other_client");
  return (
    <div className="flex flex-col gap-2">
      <h3 className="font-semibold text-sm">{t("polish.checksTitle")}</h3>
      <dl className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        {keys.map((key) => {
          const ok = item.checks?.[key] === true && !(key === "confidentiality" && namesAClient);
          return (
            <div
              key={key}
              className={`flex flex-col gap-1 border px-2.5 py-2 text-xs ${
                ok ? "border-go bg-go-wash" : "border-nogo bg-nogo-wash"
              }`}
            >
              <dt className="text-ink">{t(`polish.checks.${key}`)}</dt>
              <dd className={`flex items-center gap-1 font-semibold ${ok ? "text-go" : "text-nogo"}`}>
                {ok ? <GoIcon /> : <NoGoIcon />}
                {ok ? t("polish.checkPass") : t("polish.checkFail")}
              </dd>
            </div>
          );
        })}
      </dl>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("polish.checksClients")}</p>
      {unreadDrafts.length > 0 && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">
          {t("polish.checksUnread", {
            sections: formatNames(
              unreadDrafts.map((department) => t(`department.${department}`)),
              lng,
            ),
          })}
        </p>
      )}
    </div>
  );
}

function ProvenancePanel({ item, lng }: { item: Suggestion; lng: Language }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="font-semibold text-sm">{t("polish.sourcesTitle")}</h3>
        {item.origin === "external" && item.external_meta && (
          <span className="inline-flex items-center gap-1 rounded-sm border border-ext bg-ext-wash px-1.5 py-0.5 font-semibold text-ext text-xs">
            <ExternalIcon />
            {t("material.external")} · {item.external_meta.source}
            {item.external_meta.jurisdiction ? ` (${item.external_meta.jurisdiction})` : ""}
            {item.external_meta.effective_date
              ? `, ${t("material.effective", { date: formatPlainDate(item.external_meta.effective_date, lng) })}`
              : ""}
          </span>
        )}
      </div>
      {item.sources.length === 0 ? (
        <p className="border border-nogo bg-nogo-wash p-3 font-medium text-ink text-sm">{t("polish.noSources")}</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {item.sources.map((src) => (
            <li
              key={`${src.source_ref}:${src.page ?? ""}`}
              className="flex flex-wrap items-center justify-between gap-2 border border-rule bg-paper px-3 py-2 text-sm"
            >
              <div className="flex min-w-0 flex-col gap-1">
                <p className="break-words font-medium">
                  {item.origin === "own_record" && src.passage === null ? t("polish.passageGone") : src.title}
                </p>
                <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-ink-2 text-xs">
                  {src.page !== null && <span>{t("material.page", { page: formatCount(src.page, lng) })}</span>}
                  {src.doc_date && <span>{t("explain.dated", { date: formatPlainDate(src.doc_date, lng) })}</span>}
                  {src.stale && (
                    <span className="inline-flex items-center gap-1 font-semibold text-mid">
                      <AlertIcon />
                      {t("material.stale")}
                    </span>
                  )}
                  {src.offered_by !== null && <span>{t("offers.by", { person: src.offered_by })}</span>}
                  {src.ownership === "not_ours" && (
                    <span className="inline-flex items-center gap-1 font-semibold text-mid">
                      <AlertIcon />
                      {t("workspace.ownership.not_ours")}
                    </span>
                  )}
                </p>
                {src.passage !== null && (
                  <blockquote className="max-w-[var(--prose-measure)] whitespace-pre-line break-words border-rule-strong border-l-2 pl-3">
                    {src.passage}
                  </blockquote>
                )}
              </div>
              {src.doc_id !== null && src.page !== null && (
                <SourceClauseButton
                  docId={src.doc_id}
                  page={src.page}
                  label={t("sourceViewer.openShort", {
                    clause: item.clause_ref ?? "?",
                    page: formatCount(src.page, lng),
                  })}
                />
              )}
            </li>
          ))}
        </ul>
      )}
      {item.origin === "own_record" && item.sources.length > 0 && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">
          {t(item.sources.every((src) => src.ownership === "ours") ? "polish.ownDocument" : "polish.whoseDocument")}
        </p>
      )}
    </div>
  );
}

function SuggestionInspector({
  item,
  unreadDrafts,
  released,
  busy,
  failure,
  decision,
  sourceContainerRef,
  lng,
}: {
  item: Suggestion;
  unreadDrafts: FinalPolish["unread_drafts"];
  released: boolean;
  busy: boolean;
  failure: string | null;
  decision: Pick<
    ComponentProps<typeof DecisionForm>,
    "reason" | "reasonRef" | "reasonMissing" | "onReason" | "onDecide" | "onTakeBack"
  >;
  sourceContainerRef: React.RefObject<HTMLDivElement | null>;
  lng: Language;
}) {
  const { t } = useTranslation();
  const session = useSession();
  const acceptable = canAccept(item);
  const rejectable = canReject(item);
  const over = whyOver(item.state);
  const locked = item.decided !== null || item.state === "released" || over !== null;

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-2 border-rule border-b pb-3">
        <div className="flex flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="inline-flex items-center gap-1 rounded-sm border border-ink bg-paper px-2 py-0.5 font-semibold text-ink text-xs">
              <AiDraftIcon />
              {t("polish.aiBadge")}
            </span>
            <StateChips item={item} />
            <span className="text-ink-2 text-xs">{t(`department.${item.department}`)}</span>
          </div>
          <h3 className="font-semibold text-base leading-[1.35]">{item.anchor}</h3>
        </div>
        <div ref={sourceContainerRef}>
          <SourceClauseButton
            docId={item.doc_id}
            page={item.page}
            label={t("sourceViewer.openShort", {
              clause: item.clause_ref ?? "?",
              page: formatCount(item.page, lng),
            })}
          />
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
        <div className="flex flex-col gap-1 border border-rule bg-paper p-3">
          <p className="font-semibold text-ink-2 text-xs">{t("polish.beforeLabel")}</p>
          <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{item.original_excerpt}</p>
        </div>
        <div className="flex flex-col gap-1 border-2 border-ink bg-sheet p-3">
          <p className="font-semibold text-ink text-xs">{t("polish.afterLabel")}</p>
          <p className="max-w-[var(--prose-measure)] text-sm">{item.text}</p>
        </div>
      </div>

      <ChecksMatrix item={item} unreadDrafts={unreadDrafts} />
      <ProvenancePanel item={item} lng={lng} />
      <div className="flex flex-col gap-2">
        <h3 className="font-semibold text-sm">{t("leadInput.title")}</h3>
        <LeadInputNote lead={item.lead} />
      </div>

      <InlineAlert
        message={
          failure ??
          (!acceptable && !locked && !released ? t("polish.blockedNotice", { reason: blockedReason(t, item) }) : null)
        }
      />

      {item.lost_proof !== null && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 font-medium text-nogo text-sm">
          <BlockedIcon />
          {t(`polish.lostProof.${item.lost_proof}`)}
        </p>
      )}

      {item.decided && (
        <div className="flex max-w-[var(--prose-measure)] flex-col gap-1 text-sm">
          <p className="text-ink-2 text-xs">
            {t("polish.decidedBy", {
              decision: t(`polish.decisionWord.${item.decided.accepted ? "accepted" : "rejected"}`),
              person: item.decided.by_person,
              time: formatInstant(item.decided.at, session.time_zone, lng),
            })}
          </p>
          {item.decided.reason !== null && <p>{t("polish.reason.given", { reason: item.decided.reason })}</p>}
        </div>
      )}

      {released || over !== null ? (
        <p className="max-w-[var(--prose-measure)] border-rule border-t pt-3 text-ink-2 text-sm">
          {t(over ?? "polish.decisionsStand")}
        </p>
      ) : (
        <DecisionForm
          acceptable={acceptable}
          rejectable={rejectable}
          decided={item.decided !== null}
          busy={busy}
          {...decision}
        />
      )}
    </div>
  );
}

/** The one way the finished bid leaves the app. Only the PC that released it holds the file. */
function BidPackSave({ polish }: { polish: FinalPolish }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const zone = useSession().time_zone;
  const save = useMutation({ mutationFn: () => api.saveBidPack({ tenderId: polish.tender_id }) });
  const pack = polish.bid_pack;
  if (pack === null) return <p className="max-w-[var(--prose-measure)] text-sm">{t("polish.pack.elsewhere")}</p>;
  return (
    <div className="flex flex-col items-start gap-2">
      <p className="text-sm">
        <span className="break-words font-semibold">{pack.file_name}</span>{" "}
        <span className="text-ink-2">
          ({formatFileSize(pack.size_bytes, lng)}, {formatInstant(pack.released_at, zone, lng)})
        </span>
      </p>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
        {pack.section_files === 0
          ? t("polish.pack.whole")
          : t("polish.pack.contents", { count: pack.section_files, n: formatCount(pack.section_files, lng) })}
      </p>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("polish.pack.plain")}</p>
      <Button onClick={() => save.mutate()} disabled={save.isPending}>
        {t("polish.pack.save")}
      </Button>
      <StatusRegion tone="go" message={save.data ? t("polish.pack.saved", { file: save.data.file_name }) : null} />
      <InlineAlert message={save.isError ? t("polish.pack.failed") : null} />
    </div>
  );
}

/** What stands between the bid and its release: open gates, or a score below what the rule of the bid asks for. */
function Standing({ polish }: { polish: FinalPolish }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { rule, open_gates, open_doubts, open_critical, ready, good } = polish;
  if (open_gates > 0) {
    return (
      <p className="inline-flex items-center gap-2 font-medium text-nogo text-sm">
        <BlockedIcon />
        {t("polish.releaseBlocked", { n: formatCount(open_gates, lng) })}
      </p>
    );
  }
  if (open_critical > 0) {
    return (
      <p className="inline-flex max-w-[var(--prose-measure)] items-start gap-2 font-medium text-mid text-sm">
        <AlertIcon />
        {t("readiness.rules.openCritical", { count: open_critical, n: formatCount(open_critical, lng) })}
      </p>
    );
  }
  // The notice about the flags says it then.
  if (polish.overall_band === "go" && open_doubts > 0) return null;
  const score = rule.kind === "overall" ? polish.overall_basis_points : polish.others_basis_points;
  let text: string = t("polish.releaseReady");
  if (!ready && score === null) text = t("polish.releaseUnscored");
  if (!ready && score !== null) {
    text = t(`polish.releaseBelow.${rule.kind}`, {
      score: formatPercent(score, lng),
      least: formatPercent(rule.at_least_bp, lng),
    });
    if (good) text = `${text} ${t("polish.releaseGood")}`;
  }
  return <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{text}</p>;
}

function whyNotReleased(error: Error) {
  switch (error instanceof CoreRefusal ? error.code : null) {
    case "unavailable":
      return "polish.releaseUnavailable";
    case "refused":
    case "held_back":
      return "polish.releaseRefused";
    case "invalid":
      return "polish.releaseTooLong";
    default:
      return "polish.releaseFailed";
  }
}

/** The accepted texts that the bid cannot be released with. */
function HoldsTheRelease({
  why,
  texts,
}: {
  why: "polish.releaseUnexplained" | "polish.releaseHeldBack";
  texts: readonly Suggestion[];
}) {
  const { t, i18n } = useTranslation();
  if (texts.length === 0) return null;
  const clauses = formatNames(
    texts.map((s) => s.clause_ref ?? "?"),
    asLanguage(i18n.language),
  );
  return (
    <p className="flex max-w-[var(--prose-measure)] items-start gap-2 font-medium text-nogo text-sm">
      <BlockedIcon />
      {t(why, { count: texts.length, clauses })}
    </p>
  );
}

function ReleaseBar({
  polish,
  desk,
  busy,
  error,
  onRelease,
}: {
  polish: FinalPolish;
  desk: AuthorityDesk;
  busy: boolean;
  error: Error | null;
  onRelease: () => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  // The desk is read more often, so it can know first that this round came back.
  const sentBack = isSentBack(desk) && desk.release?.round === polish.round;
  const approved =
    !sentBack &&
    (polish.tender_status === "approved" || polish.tender_status === "submitted" || polish.bid_pack !== null);
  // Accepted in a version of the app that did not ask why. The core releases no text without a reason.
  const unexplained = polish.suggestions.filter((s) => s.state === "accepted" && !s.decided?.reason);
  const heldBack = polish.suggestions.filter((s) => HOLDS_THE_RELEASE.has(s.lost_proof));
  /** The bid pack will not hold these. */
  const withoutDraft = desk.sections.filter((s) => s.versions.length === 0).map((s) => s.department);

  return (
    <Panel
      title={t("polish.releaseSection")}
      headerAction={
        <ConfirmButton
          title={t("polish.releaseConfirmTitle", { tender: polish.tender_title })}
          body={t("polish.releaseConfirmBody", {
            accepted: formatCount(polish.suggestions.filter((s) => s.state === "accepted").length, lng),
          })}
          confirmLabel={t("polish.releaseConfirmButton")}
          onConfirm={onRelease}
          disabled={approved || !polish.ready || unexplained.length + heldBack.length > 0 || busy}
        >
          <LockIcon />
          {t("polish.releaseButton")}
        </ConfirmButton>
      }
    >
      {!approved && <SentBackNotice desk={desk} />}
      {approved ? (
        <>
          <p className="inline-flex items-center gap-2 font-semibold text-go text-sm">
            <GoIcon />
            {t("polish.releasedBanner")}
          </p>
          <BidPackSave polish={polish} />
          <ReleaseAnswers desk={desk} />
        </>
      ) : (
        <Standing polish={polish} />
      )}
      <OpenDoubtsNotice desk={desk} />
      {!approved && polish.not_in_tender.length > 0 && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 text-mid text-sm">
          <AlertIcon />
          {t("polish.releaseNotInTender", { names: formatNames(polish.not_in_tender, lng) })}
        </p>
      )}
      {!approved && <HoldsTheRelease why="polish.releaseUnexplained" texts={unexplained} />}
      {!approved && <HoldsTheRelease why="polish.releaseHeldBack" texts={heldBack} />}
      {!approved && withoutDraft.length > 0 && (
        <p className="max-w-[var(--prose-measure)] text-sm">
          {t("polish.releaseWithoutDraft", {
            sections: formatNames(
              withoutDraft.map((department) => t(`department.${department}`)),
              lng,
            ),
          })}
        </p>
      )}
      <InlineAlert message={error === null ? null : t(whyNotReleased(error))} />
    </Panel>
  );
}

/** Human-in-the-loop Final Polish review with C-09/C-10 enforcement and WCAG 2.1.4 keyboard control. */
export function FinalPolishScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const oversightId = useId();
  const filterId = useId();
  const sourceContainerRef = useRef<HTMLDivElement | null>(null);

  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [shortcutsOn, setShortcutsOn] = useState(true);
  const [announcement, setAnnouncement] = useState("");
  const { reasonFor, fieldFor, forget } = useReasons();

  const inspectorRef = useRef<HTMLDivElement | null>(null);

  const [{ data: polish, refetch: readPolish }, { data: desk }] = useSuspenseQueries({
    queries: [
      // Both may be read by themselves: the core does not count it as activity, which would hold off the lock (FR-74).
      // Each suggestion stands beside the latest draft and the status of its lead, and both can arrive at any time.
      { queryKey: ["final-polish", tenderId], queryFn: () => api.finalPolish({ tenderId }), refetchInterval: 30_000 },
      { queryKey: ["desk", tenderId], queryFn: () => api.authorityDesk({ tenderId }), refetchInterval: 30_000 },
    ],
  });
  const askedFor = useMemo(() => desk.requirements.filter(isAsked), [desk.requirements]);

  const visible = useMemo(
    () => polish.suggestions.filter((s) => filter === "all" || filterOf(s) === filter),
    [polish.suggestions, filter],
  );

  const activeIndex = Math.max(
    0,
    visible.findIndex((s) => s.suggestion_id === selectedId),
  );
  const active = visible[activeIndex] ?? null;

  const decideMutation = useMutation({
    mutationFn: (made: { suggestion: Suggestion; accepted: boolean; reason: string }) =>
      api.decideSuggestion({
        tenderId,
        suggestionId: made.suggestion.suggestion_id,
        accepted: made.accepted,
        reason: made.reason,
      }),
    onSuccess: async (updated, { suggestion, accepted }) => {
      await showReply(queryClient, ["final-polish", tenderId], updated);
      forget(suggestion.suggestion_id);
      void queryClient.invalidateQueries({ queryKey: ["change-trace", tenderId] });
      setAnnouncement(
        t(accepted ? "polish.announced.accepted" : "polish.announced.rejected", {
          clause: suggestion.clause_ref ?? "?",
        }),
      );
    },
  });

  const takeBackMutation = useMutation({
    mutationFn: (suggestion: Suggestion) =>
      api.takeBackSuggestion({ tenderId, suggestionId: suggestion.suggestion_id }),
    onSuccess: async (updated, suggestion) => {
      await showReply(queryClient, ["final-polish", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["change-trace", tenderId] });
      setAnnouncement(t("polish.announced.takenBack", { clause: suggestion.clause_ref ?? "?" }));
      // Its button is gone, and the focus would go with it.
      inspectorRef.current?.focus();
    },
  });
  const released = !BEFORE_RELEASE.has(polish.tender_status);
  /** The last press that the core refused, as long as the suggestion it was about is on show. */
  const failureFor = (suggestionId: string): string | null => {
    if (decideMutation.isError && decideMutation.variables.suggestion.suggestion_id === suggestionId) {
      return t("polish.decideFailed");
    }
    const takenBack = takeBackMutation.isError && takeBackMutation.variables.suggestion_id === suggestionId;
    return takenBack ? t("polish.takeBackFailed") : null;
  };

  const releaseMutation = useMutation({
    mutationFn: () => api.releaseBid({ tenderId }),
    onSuccess: async (updated) => {
      await showReply(queryClient, ["final-polish", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["change-trace", tenderId] });
      if (updated.tender_status === "approved" || updated.tender_status === "submitted") {
        setAnnouncement(t("polish.announced.released"));
      }
    },
    // The core refuses also what changed since the screen was read.
    onError: () => {
      void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
    },
  });

  // The bid holds what was accepted when the release began.
  const deciding = decideMutation.isPending || takeBackMutation.isPending || releaseMutation.isPending;

  const decideActive = useCallback(
    (accepted: boolean) => {
      if (!active || deciding || released || active.decided !== null || active.state === "released") return;
      if (accepted) {
        if (!canAccept(active)) {
          setAnnouncement(t("polish.announced.refused"));
          return;
        }
      } else if (!canReject(active)) {
        return;
      }
      const reason = reasonFor(active.suggestion_id, accepted);
      if (reason !== null) decideMutation.mutate({ suggestion: active, accepted, reason });
    },
    [active, deciding, released, reasonFor, decideMutation, t],
  );

  useEffect(() => {
    if (!shortcutsOn) return;
    const onKeyDown = (event: KeyboardEvent) =>
      handlePolishShortcut(event, {
        visible,
        activeIndex,
        active,
        select: (id) => {
          setSelectedId(id);
          setAnnouncement(visible.find((s) => s.suggestion_id === id)?.anchor ?? "");
        },
        decide: decideActive,
        openSource: () => sourceContainerRef.current?.querySelector("button")?.click(),
      });
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [shortcutsOn, visible, activeIndex, active, decideActive]);

  // The keyboard walks the whole queue, so the row it stands on stays on show.
  const queue = useFirstRows(visible, { filter, atLeast: activeIndex + 1 });
  const toDecide = polish.suggestions.filter((s) => whyOver(s.state) === null);
  const decidedCount = toDecide.filter((s) => s.decided !== null || s.state === "released").length;
  const overallScore =
    polish.overall_basis_points !== null && polish.overall_band !== null
      ? { basis_points: polish.overall_basis_points, band: polish.overall_band }
      : null;

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-baseline justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="font-semibold text-2xl leading-tight">{t("polish.title")}</h1>
          <p className="text-ink-2 text-sm">
            {polish.tender_title} · {t("polish.round", { n: formatCount(polish.round, lng) })} ·{" "}
            {t(`polish.tenderStatus.${polish.tender_status}`)}
          </p>
        </div>
        <VerdictChip score={overallScore} blocked={polish.blocked} held={polish.open_critical > 0} good={polish.good} />
      </header>

      <section
        aria-labelledby={oversightId}
        className="flex flex-col gap-1 border border-ink bg-paper px-4 py-3 text-ink text-sm"
      >
        <h2 id={oversightId} className="flex items-center gap-2 font-semibold text-ink text-lg leading-[1.33]">
          <AiDraftIcon />
          {t("polish.oversightTitle")}
        </h2>
        <p className="max-w-[var(--prose-measure)]">{t("polish.oversightBody")}</p>
      </section>

      {(polish.automation_hygiene.rapid_accept_warning || polish.automation_hygiene.high_override_warning) && (
        <section
          aria-label={t("polish.hygieneTitle")}
          className="flex flex-col gap-1.5 border border-mid bg-mid-wash px-4 py-3 text-ink text-sm"
        >
          <p className="flex items-center gap-2 font-semibold text-mid">
            <AlertIcon />
            {t("polish.hygieneTitle")}
          </p>
          {polish.automation_hygiene.rapid_accept_warning && (
            <p className="max-w-[var(--prose-measure)] text-xs">
              {t("polish.hygieneRapidAccept", {
                streak: formatCount(polish.automation_hygiene.max_rapid_accept_streak, lng),
              })}
            </p>
          )}
          {polish.automation_hygiene.high_override_warning && (
            <p className="max-w-[var(--prose-measure)] text-xs">
              {t("polish.hygieneHighOverride", {
                pct: formatRatio(polish.automation_hygiene.override_ratio_bp, lng),
                overrides: formatCount(polish.automation_hygiene.override_count, lng),
                total: formatCount(polish.automation_hygiene.live_requirement_count, lng),
              })}
            </p>
          )}
        </section>
      )}

      <OffersForAuthority tenderId={tenderId} />

      {!released && (
        <DraftSuggestionPanel
          tenderId={tenderId}
          polish={polish}
          requirements={askedFor}
          onCheckAgain={readPolish}
          shownId={active?.suggestion_id ?? null}
          onShow={(suggestionId) => {
            setFilter("all");
            setSelectedId(suggestionId);
            inspectorRef.current?.focus();
          }}
        />
      )}

      <div className="flex flex-wrap items-center justify-between gap-3 border border-rule-strong bg-sheet px-4 py-2.5 text-sm">
        <div className="flex flex-wrap items-center gap-4">
          <div className="flex items-center gap-2">
            <label htmlFor={filterId} className="font-medium text-ink-2 text-xs">
              {t("polish.filterLabel")}
            </label>
            <SelectInput id={filterId} value={filter} onChange={(e) => setFilter(e.target.value as QueueFilter)}>
              <option value="all">{t("polish.filterAll")}</option>
              <option value="passed_checks">{t("polish.filterPending")}</option>
              <option value="failed_checks">{t("polish.filterBlocked")}</option>
              <option value="accepted">{t("polish.filterAccepted")}</option>
              <option value="rejected">{t("polish.filterRejected")}</option>
              <option value="released">{t("polish.filterReleased")}</option>
            </SelectInput>
          </div>
          <span className="font-semibold">
            {t("polish.progress", {
              decided: formatCount(decidedCount, lng),
              total: formatCount(toDecide.length, lng),
            })}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <Button aria-pressed={shortcutsOn} onClick={() => setShortcutsOn((prev) => !prev)}>
            {t("polish.shortcutsToggle")}
          </Button>
          {shortcutsOn && <span className="text-ink-2 text-xs">{t("polish.shortcutsHint")}</span>}
        </div>
      </div>

      <p role="status" aria-live="polite" className="sr-only">
        {announcement}
      </p>

      <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-[2fr_3fr]">
        <Panel title={t("polish.queueTitle")}>
          {visible.length === 0 ? (
            <p className="text-ink-2 text-sm">
              {t(polish.suggestions.length === 0 ? "polish.queueNone" : "polish.queueEmpty")}
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {queue.rows.map((item) => {
                const selected = active?.suggestion_id === item.suggestion_id;
                return (
                  <li key={item.suggestion_id}>
                    <button
                      type="button"
                      aria-current={selected ? "true" : undefined}
                      onClick={() => setSelectedId(item.suggestion_id)}
                      className={`flex w-full flex-col gap-1.5 rounded-sm border p-3 text-left text-sm hover:bg-paper ${
                        selected ? "border-2 border-ink bg-paper" : "border-rule-strong bg-sheet"
                      }`}
                    >
                      <div className="flex flex-wrap items-center gap-1.5">
                        <StateChips item={item} />
                        {item.origin === "external" && (
                          <span className="inline-flex items-center gap-1 rounded-sm border border-ext bg-ext-wash px-1.5 py-0.5 font-semibold text-ext text-xs">
                            <ExternalIcon />
                            {t("material.external")}
                          </span>
                        )}
                      </div>
                      <p className="font-semibold">{item.anchor}</p>
                      <p className="text-ink-2 text-xs">
                        {t(`department.${item.department}`)} ·{" "}
                        {t("explain.clause", {
                          clause: item.clause_ref ?? "?",
                          page: formatCount(item.page, lng),
                        })}
                      </p>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          <MoreRows list={queue} />
        </Panel>

        <Panel title={t("polish.inspectorTitle")}>
          <div ref={inspectorRef} tabIndex={-1}>
            {active ? (
              <SuggestionInspector
                item={active}
                unreadDrafts={polish.unread_drafts}
                released={released}
                busy={deciding}
                failure={failureFor(active.suggestion_id)}
                decision={{
                  ...fieldFor(active.suggestion_id),
                  onDecide: decideActive,
                  onTakeBack: () => takeBackMutation.mutate(active),
                }}
                sourceContainerRef={sourceContainerRef}
                lng={lng}
              />
            ) : (
              <p className="text-ink-2 text-sm">{t("polish.selectPrompt")}</p>
            )}
          </div>
        </Panel>
      </div>

      <OnlineDraftPanel
        tenderId={tenderId}
        requirements={askedFor}
        defaultReqId={active?.req_id}
        saveAsSuggestion={true}
      />

      <ReleaseBar
        polish={polish}
        desk={desk}
        busy={releaseMutation.isPending}
        error={releaseMutation.error}
        onRelease={() => releaseMutation.mutate()}
      />

      <ChangeTracePanel tenderId={tenderId} desk={desk} />
    </div>
  );
}
