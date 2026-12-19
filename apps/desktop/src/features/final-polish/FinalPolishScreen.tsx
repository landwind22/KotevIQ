import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { FinalPolish, Suggestion, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant, formatPlainDate, type Language } from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import {
  AiDraftIcon,
  BlockedIcon,
  ExternalIcon,
  GoIcon,
  IntermediateIcon,
  LockIcon,
  NoGoIcon,
  UnscoredIcon,
} from "../../shared/ui/icons";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";

type QueueFilter = "all" | "passed_checks" | "failed_checks" | "accepted" | "rejected" | "released";

const STATE_LOOK: Record<Suggestion["state"], ChipLook> = {
  proposed: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong border-dashed" },
  passed_checks: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  failed_checks: { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  accepted: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  rejected: { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" },
  released: { icon: LockIcon, className: "text-go bg-go-wash border-go border-2" },
};

function canAccept(item: Suggestion): boolean {
  if (item.state !== "passed_checks" || item.decided !== null) return false;
  if (item.sources.length === 0 || item.checks === null) return false;
  return item.checks.freshness && item.checks.confidentiality && item.checks.consistency && item.checks.coverage;
}

function canReject(item: Suggestion): boolean {
  return item.decided === null && item.state !== "released";
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  if (target.isContentEditable) return true;
  return target.closest('[role="dialog"]') !== null;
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
  if (key === "a") {
    event.preventDefault();
    ctx.decide(true);
  } else if (key === "r" && ctx.active.state !== "released") {
    event.preventDefault();
    ctx.decide(false);
  } else if (key === "s") {
    event.preventDefault();
    ctx.openSource();
  }
}

function ChecksMatrix({ item }: { item: Suggestion }) {
  const { t } = useTranslation();
  const keys = ["freshness", "confidentiality", "consistency", "coverage"] as const;
  return (
    <div>
      <h3 className="mb-2 font-semibold text-sm">{t("polish.checksTitle")}</h3>
      <dl className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        {keys.map((key) => {
          const ok = item.checks?.[key] === true;
          return (
            <div
              key={key}
              className={`border px-2.5 py-2 text-xs ${ok ? "border-go bg-go-wash" : "border-nogo bg-nogo-wash"}`}
            >
              <dt className="text-ink">{t(`polish.checks.${key}`)}</dt>
              <dd className={`mt-1 flex items-center gap-1 font-semibold ${ok ? "text-go" : "text-nogo"}`}>
                {ok ? <GoIcon /> : <NoGoIcon />}
                {ok ? t("polish.checkPass") : t("polish.checkFail")}
              </dd>
            </div>
          );
        })}
      </dl>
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
              <div>
                <p className="font-medium">{src.title}</p>
                <p className="text-ink-2 text-xs">
                  <span className="font-mono">{src.source_ref}</span>
                  {src.doc_date && ` · ${formatPlainDate(src.doc_date, lng)}`}
                  {src.stale && <span className="ml-2 font-semibold text-mid">{t("material.stale")}</span>}
                </p>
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
    </div>
  );
}

function SuggestionInspector({
  item,
  busy,
  onDecide,
  sourceContainerRef,
  lng,
}: {
  item: Suggestion;
  busy: boolean;
  onDecide: (accepted: boolean) => void;
  sourceContainerRef: React.RefObject<HTMLDivElement | null>;
  lng: Language;
}) {
  const { t } = useTranslation();
  const session = useSession();
  const acceptable = canAccept(item);
  const rejectable = canReject(item);
  const locked = item.decided !== null || item.state === "released";

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-2 border-rule border-b pb-3">
        <div>
          <div className="mb-1 flex flex-wrap items-center gap-2">
            <span className="inline-flex items-center gap-1 rounded-sm border border-ink bg-paper px-2 py-0.5 font-semibold text-ink text-xs">
              <AiDraftIcon />
              {t("polish.aiBadge")}
            </span>
            <Chip look={STATE_LOOK[item.state]}>{t(`polish.state.${item.state}`)}</Chip>
            <span className="text-ink-2 text-xs">{t(`department.${item.department}`)}</span>
          </div>
          <h3 className="font-semibold text-base">{item.anchor}</h3>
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
        <div className="border border-rule bg-paper p-3">
          <p className="mb-1 font-semibold text-ink-2 text-xs">{t("polish.beforeLabel")}</p>
          <p className="text-ink-2 text-sm line-through">{item.original_excerpt}</p>
        </div>
        <div className="border-2 border-ink bg-sheet p-3">
          <p className="mb-1 font-semibold text-ink text-xs">{t("polish.afterLabel")}</p>
          <p className="text-sm">{item.text}</p>
        </div>
      </div>

      <ChecksMatrix item={item} />
      <ProvenancePanel item={item} lng={lng} />

      {!acceptable && !locked && (
        <div role="alert" className="flex items-start gap-2 border-2 border-nogo bg-nogo-wash p-3 text-sm">
          <BlockedIcon />
          <p className="font-medium text-ink">
            {t("polish.blockedNotice", { reason: item.refusal_reason ?? t("polish.noSources") })}
          </p>
        </div>
      )}

      {item.decided && (
        <p className="text-ink-2 text-xs">
          {t("polish.decidedBy", {
            decision: t(`polish.decisionWord.${item.decided.accepted ? "accepted" : "rejected"}`),
            person: item.decided.by_person,
            time: formatInstant(item.decided.at, session.time_zone, lng),
          })}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-3 border-rule border-t pt-3">
        <Button disabled={!acceptable || busy || locked} onClick={() => onDecide(true)}>
          <GoIcon />
          {t("polish.accept")}
        </Button>
        <Button disabled={!rejectable || busy} onClick={() => onDecide(false)}>
          <NoGoIcon />
          {t("polish.reject")}
        </Button>
      </div>
    </div>
  );
}

function ReleaseBar({
  polish,
  busy,
  error,
  onRelease,
}: {
  polish: FinalPolish;
  busy: boolean;
  error: Error | null;
  onRelease: () => void;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const headingId = useId();
  const approved = polish.tender_status === "approved" || polish.tender_status === "submitted";
  const failureMessage =
    error instanceof CoreRefusal && error.code === "unavailable"
      ? t("polish.releaseUnavailable")
      : t("polish.releaseFailed");

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex flex-col gap-1">
          <h2 id={headingId} className="font-semibold text-lg">
            {t("polish.releaseSection")}
          </h2>
          {approved ? (
            <p className="inline-flex items-center gap-2 font-semibold text-go text-sm">
              <GoIcon />
              {t("polish.releasedBanner")}
            </p>
          ) : polish.open_gates > 0 ? (
            <p className="inline-flex items-center gap-2 font-medium text-nogo text-sm">
              <BlockedIcon />
              {t("polish.releaseBlocked", { n: formatCount(polish.open_gates, lng) })}
            </p>
          ) : (
            <p className="text-ink-2 text-sm">{t("polish.releaseReady")}</p>
          )}
          {error && (
            <p role="alert" className="inline-flex items-center gap-1.5 font-semibold text-nogo text-xs">
              <BlockedIcon />
              {failureMessage}
            </p>
          )}
        </div>
        <Button disabled={approved || polish.open_gates > 0 || busy} onClick={onRelease}>
          <LockIcon />
          {t("polish.releaseButton")}
        </Button>
      </div>
    </section>
  );
}

/** Human-in-the-loop Final Polish review with C-09/C-10 enforcement and WCAG 2.1.4 keyboard control. */
export function FinalPolishScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const oversightId = useId();
  const queueId = useId();
  const inspectorId = useId();
  const sourceContainerRef = useRef<HTMLDivElement | null>(null);

  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [shortcutsOn, setShortcutsOn] = useState(true);
  const [announcement, setAnnouncement] = useState("");

  const { data: polish } = useSuspenseQuery({
    queryKey: ["final-polish", tenderId],
    queryFn: () => api.finalPolish({ tenderId }),
  });

  const visible = useMemo(
    () => (filter === "all" ? polish.suggestions : polish.suggestions.filter((s) => s.state === filter)),
    [polish.suggestions, filter],
  );

  const activeIndex = Math.max(
    0,
    visible.findIndex((s) => s.suggestion_id === selectedId),
  );
  const active = visible[activeIndex] ?? null;

  const decideMutation = useMutation({
    mutationFn: ({ suggestion, accepted }: { suggestion: Suggestion; accepted: boolean }) =>
      api.decideSuggestion({ tenderId, suggestionId: suggestion.suggestion_id, accepted }),
    onSuccess: (updated, { suggestion, accepted }) => {
      queryClient.setQueryData(["final-polish", tenderId], updated);
      setAnnouncement(
        t(accepted ? "polish.announced.accepted" : "polish.announced.rejected", {
          clause: suggestion.clause_ref ?? "?",
        }),
      );
    },
    onError: () => {
      setAnnouncement(t("polish.announced.refused"));
    },
  });

  const releaseMutation = useMutation({
    mutationFn: () => api.releaseBid({ tenderId }),
    onSuccess: (updated) => {
      queryClient.setQueryData(["final-polish", tenderId], updated);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      if (updated.tender_status === "approved" || updated.tender_status === "submitted") {
        setAnnouncement(t("polish.announced.released"));
      }
    },
  });

  const decideActive = useCallback(
    (accepted: boolean) => {
      if (!active || decideMutation.isPending || active.decided !== null || active.state === "released") return;
      if (accepted) {
        if (!canAccept(active)) {
          setAnnouncement(t("polish.announced.refused"));
          return;
        }
      } else if (!canReject(active)) {
        return;
      }
      decideMutation.mutate({ suggestion: active, accepted });
    },
    [active, decideMutation, t],
  );

  useEffect(() => {
    if (!shortcutsOn) return;
    const onKeyDown = (event: KeyboardEvent) =>
      handlePolishShortcut(event, {
        visible,
        activeIndex,
        active,
        select: setSelectedId,
        decide: decideActive,
        openSource: () => sourceContainerRef.current?.querySelector("button")?.click(),
      });
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [shortcutsOn, visible, activeIndex, active, decideActive]);

  const decidedCount = polish.suggestions.filter((s) => s.decided !== null || s.state === "released").length;
  const overallScore =
    polish.overall_basis_points !== null && polish.overall_band !== null
      ? { basis_points: polish.overall_basis_points, band: polish.overall_band }
      : null;

  return (
    <div className="flex flex-col gap-5">
      <header className="flex flex-wrap items-baseline justify-between gap-3">
        <div>
          <h1 className="font-semibold text-2xl leading-tight">{t("polish.title")}</h1>
          <p className="text-ink-2 text-sm">
            {polish.tender_title} · {t("polish.round", { n: formatCount(polish.round, lng) })} ·{" "}
            {t(`polish.tenderStatus.${polish.tender_status}`)}
          </p>
        </div>
        <VerdictChip score={overallScore} blocked={polish.blocked} />
      </header>

      <section aria-labelledby={oversightId} className="border border-ink bg-paper px-4 py-3 text-ink text-sm">
        <h2 id={oversightId} className="flex items-center gap-2 font-semibold text-ink">
          <AiDraftIcon />
          {t("polish.oversightTitle")}
        </h2>
        <p className="mt-1 max-w-prose">{t("polish.oversightBody")}</p>
      </section>

      <div className="flex flex-wrap items-center justify-between gap-3 border border-rule-strong bg-sheet px-4 py-2.5 text-sm">
        <div className="flex flex-wrap items-center gap-4">
          <label className="flex items-center gap-2">
            <span className="text-ink-2">{t("polish.filterLabel")}</span>
            <select
              value={filter}
              onChange={(e) => setFilter(e.target.value as QueueFilter)}
              className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
            >
              <option value="all">{t("polish.filterAll")}</option>
              <option value="passed_checks">{t("polish.filterPending")}</option>
              <option value="failed_checks">{t("polish.filterBlocked")}</option>
              <option value="accepted">{t("polish.filterAccepted")}</option>
              <option value="rejected">{t("polish.filterRejected")}</option>
              <option value="released">{t("polish.filterReleased")}</option>
            </select>
          </label>
          <span className="font-semibold">
            {t("polish.progress", {
              decided: formatCount(decidedCount, lng),
              total: formatCount(polish.suggestions.length, lng),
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

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-[2fr_3fr]">
        <section aria-labelledby={queueId} className="min-w-0 border border-rule-strong bg-sheet p-4">
          <h2 id={queueId} className="mb-3 font-semibold text-lg">
            {t("polish.queueTitle")}
          </h2>
          {visible.length === 0 ? (
            <p className="text-ink-2 text-sm">{t("polish.queueEmpty")}</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {visible.map((item) => {
                const selected = active?.suggestion_id === item.suggestion_id;
                return (
                  <li key={item.suggestion_id}>
                    <button
                      type="button"
                      aria-current={selected ? "true" : undefined}
                      onClick={() => setSelectedId(item.suggestion_id)}
                      className={`flex w-full flex-col gap-1.5 rounded-sm border p-3 text-left text-sm hover:bg-paper ${
                        selected ? "border-2 border-ink bg-paper" : "border-rule bg-sheet"
                      }`}
                    >
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Chip look={STATE_LOOK[item.state]}>{t(`polish.state.${item.state}`)}</Chip>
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
        </section>

        <section aria-labelledby={inspectorId} className="min-w-0 border border-rule-strong bg-sheet p-4">
          <h2 id={inspectorId} className="mb-3 font-semibold text-lg">
            {t("polish.inspectorTitle")}
          </h2>
          {active ? (
            <SuggestionInspector
              item={active}
              busy={decideMutation.isPending}
              onDecide={decideActive}
              sourceContainerRef={sourceContainerRef}
              lng={lng}
            />
          ) : (
            <p className="text-ink-2 text-sm">{t("polish.selectPrompt")}</p>
          )}
        </section>
      </div>

      <ReleaseBar
        polish={polish}
        busy={releaseMutation.isPending}
        error={releaseMutation.error}
        onRelease={() => releaseMutation.mutate()}
      />
    </div>
  );
}
