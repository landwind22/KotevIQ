import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, ChangeTrace, TenderId } from "../bindings/schema";
import { useApi, useSession } from "./core";
import { useCountingText } from "./counting";
import { FlagAsWrong } from "./doubts";
import { asLanguage, formatCount, formatInstant, formatPlainDate } from "./i18n/format";
import { LeadInputNote } from "./lead-input";
import { Button } from "./ui/button";
import { Chip, type ChipLook } from "./ui/chip";
import { Disclosure } from "./ui/disclosure";
import { BlockedIcon, GoIcon, NoGoIcon, UnscoredIcon } from "./ui/icons";
import { MoreRows, useFirstRows } from "./ui/long-list";
import { InlineAlert } from "./ui/notice";
import { Panel } from "./ui/panel";

type Change = ChangeTrace["changes"][number];
type What = Change["what"];

const PLAIN: ChipLook = { icon: UnscoredIcon, className: "text-ink border-rule-strong" };
const LOOK: Record<ReturnType<typeof kindOf>, ChipLook> = {
  accepted: { icon: GoIcon, className: "text-go border-go" },
  rejected: { icon: NoGoIcon, className: "text-nogo border-nogo" },
  taken_back: PLAIN,
  status_set: PLAIN,
  item_waived: PLAIN,
  gate_set: { icon: BlockedIcon, className: "text-ink border-ink" },
  gate_taken_away: PLAIN,
  counting_set: PLAIN,
  left_out: { icon: NoGoIcon, className: "text-nogo border-nogo" },
  moved: PLAIN,
  reading_corrected: PLAIN,
  reading_struck: { icon: NoGoIcon, className: "text-nogo border-nogo" },
};

/** What the app does not ask a reason for, so that an empty one is no gap in the trace. */
const NEEDS_NONE: Partial<Record<ReturnType<typeof kindOf>, "needsNone">> = {
  rejected: "needsNone",
  taken_back: "needsNone",
  left_out: "needsNone",
  moved: "needsNone",
};

function kindOf(what: What) {
  if (what.kind === "text_decided") return what.decision;
  if (what.kind === "gate_set") return what.is_gate ? ("gate_set" as const) : ("gate_taken_away" as const);
  return what.kind;
}

function Row({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-1 gap-x-4 gap-y-0.5 sm:grid-cols-[10rem_1fr]">
      <dt className="font-medium text-ink-2 text-xs sm:pt-0.5">{term}</dt>
      <dd className="min-w-0 max-w-[var(--prose-measure)] break-words text-sm">{children}</dd>
    </div>
  );
}

function Sources({ what }: { what: Extract<What, { kind: "text_decided" }> }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const outside = what.origin === "external" ? `${t("material.external")} · ` : "";
  if (what.sources === null) return `${outside}${t("changeTrace.sourceElsewhere")}`;
  if (what.sources.length === 0) return t("changeTrace.noSource");
  return (
    <ul className="flex flex-col gap-2">
      {what.sources.map((source) => (
        <li key={`${source.title}:${source.page}:${source.doc_date}:${source.passage}`} className="flex flex-col gap-1">
          <span>
            {outside}
            {[
              source.title ?? t("changeTrace.sourceErased"),
              source.page !== null && t("material.page", { page: formatCount(source.page, lng) }),
              source.doc_date !== null && t("explain.dated", { date: formatPlainDate(source.doc_date, lng) }),
              source.offered_by !== null && t("offers.by", { person: source.offered_by }),
            ]
              .filter(Boolean)
              .join(" · ")}
          </span>
          {source.passage !== null && (
            <blockquote className="whitespace-pre-line border-rule-strong border-l-2 pl-3 text-ink-2">
              {source.passage}
            </blockquote>
          )}
        </li>
      ))}
    </ul>
  );
}

/** What was changed, in the words of its kind. */
function Changed({ what }: { what: What }) {
  const { t, i18n } = useTranslation();
  const inWords = useCountingText();
  const lng = asLanguage(i18n.language);
  switch (what.kind) {
    case "text_decided":
      return (
        <>
          <Row term={t("changeTrace.text")}>
            {what.text}
            {what.released_in !== null && (
              <span className="block text-ink-2 text-xs">
                {t(what.decision === "left_out" ? "changeTrace.leftOutOf" : "changeTrace.releasedIn", {
                  n: formatCount(what.released_in, lng),
                })}
              </span>
            )}
          </Row>
          <Row term={t("changeTrace.source")}>
            <Sources what={what} />
          </Row>
        </>
      );
    case "status_set":
      return (
        <Row term={t("changeTrace.status")}>
          {t("changeTrace.fromTo", {
            from: t(`requirementStatus.${what.from}`),
            to: t(`requirementStatus.${what.to}`),
          })}
        </Row>
      );
    case "item_waived":
      return (
        <>
          <Row term={t("changeTrace.item")}>{what.brief}</Row>
          <Row term={t("changeTrace.status")}>
            {t("changeTrace.fromTo", {
              from: t(`missingStatus.${what.was_requested ? "requested" : "open"}`),
              to: t("missingStatus.waived"),
            })}
          </Row>
        </>
      );
    case "moved":
      return (
        <Row term={t("changeTrace.movedTo")}>
          {t("changeTrace.movedAway", {
            department: t(`department.${what.to}`),
            status: t(`requirementStatus.${what.dropped}`),
          })}
        </Row>
      );
    case "reading_corrected":
      return (
        <>
          <Row term={t("changeTrace.correctedTo")}>{what.to}</Row>
          <Row term={t("changeTrace.binds")}>
            {what.was === what.binding
              ? t(`doubts.binding.name.${what.binding}`)
              : t("changeTrace.fromTo", {
                  from: t(`doubts.binding.name.${what.was}`),
                  to: t(`doubts.binding.name.${what.binding}`),
                })}
          </Row>
        </>
      );
    case "gate_set":
      return <Row term={t("changeTrace.before")}>{t(`changeTrace.${what.was_gate ? "wasGate" : "wasNoGate"}`)}</Row>;
    case "counting_set":
      return (
        <Row term={t("changeTrace.counts")}>
          {t("changeTrace.fromTo", { from: inWords(what.from), to: inWords(what.to) })}
        </Row>
      );
    case "reading_struck":
      return null;
  }
}

/** Whether the last release put this text into the bid, for a requirement that still counts. */
function isInLastRelease({ req_id, what }: Change, desk: AuthorityDesk) {
  return (
    what.kind === "text_decided" &&
    what.decision === "accepted" &&
    what.released_in !== null &&
    what.released_in === desk.release?.round &&
    desk.requirements.some((req) => req.req_id === req_id && req.superseded === null)
  );
}

function ChangeEntry({ change, desk }: { change: Change; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  const kind = kindOf(change.what);
  return (
    <li className="flex flex-col gap-2 border-rule border-b py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Chip wrap look={LOOK[kind]}>
          {t(`changeTrace.kind.${kind}`)}
        </Chip>
        <h4 className="font-semibold text-sm">
          {t("explain.clause", { clause: change.clause_ref ?? "?", page: formatCount(change.page, lng) })}
        </h4>
        <span className="text-ink-2 text-xs">{t(`department.${change.department}`)}</span>
      </div>
      <dl className="flex flex-col gap-2">
        <Row term={t("changeTrace.by")}>
          {t("changeTrace.byAt", {
            person: change.by_person,
            time: formatInstant(change.at, session.time_zone, lng),
          })}
        </Row>
        <Row term={t("changeTrace.asks")}>{change.quote}</Row>
        <Changed what={change.what} />
        <Row term={t("changeTrace.reason")}>{change.reason ?? t(`changeTrace.${NEEDS_NONE[kind] ?? "noReason"}`)}</Row>
        <Row term={t("changeTrace.lead")}>
          <LeadInputNote lead={change.lead} />
        </Row>
      </dl>
      {isInLastRelease(change, desk) && (
        <div className="flex flex-wrap items-center gap-2">
          <FlagAsWrong desk={desk} reqId={change.req_id} acceptedAt={change.at} clause={change.clause_ref ?? "?"} />
        </div>
      )}
    </li>
  );
}

/** The decisions on a text reach the Bid Manager only with a release (C-19), so the two read different sentences. */
const useReader = () => (useSession().role === "authority" ? "authority" : "bid_manager");

/** A sync can add an older change between two others, so a change is known by what it says and not by its place. */
function withKeys(changes: Change[]) {
  const seen = new Map<string, number>();
  return changes.map((change) => {
    const { what } = change;
    const said = what.kind === "text_decided" ? `${what.decision}:${what.text}` : what.kind;
    const same = `${change.at}:${change.req_id}:${said}`;
    const nth = (seen.get(same) ?? 0) + 1;
    seen.set(same, nth);
    return { key: `${same}:${nth}`, change };
  });
}

function ChangeList({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t } = useTranslation();
  const api = useApi();
  const reader = useReader();
  const trace = useQuery({
    queryKey: ["change-trace", tenderId],
    queryFn: () => api.changeTrace({ tenderId }),
    // Each opening of the screen reads it again, because another screen or PC may have added a change.
    staleTime: 0,
  });
  const list = useFirstRows(withKeys(trace.data?.changes ?? []));
  if (trace.isError) {
    return (
      <>
        <InlineAlert message={t("changeTrace.failed")} />
        <div>
          <Button onClick={() => void trace.refetch()}>{t("changeTrace.again")}</Button>
        </div>
      </>
    );
  }
  if (trace.isPending) return <p className="text-ink-2 text-sm">{t("changeTrace.loading")}</p>;
  if (list.rows.length === 0) return <p className="text-ink-2 text-sm">{t(`changeTrace.none.${reader}`)}</p>;
  return (
    <>
      <ol className="flex flex-col">
        {list.rows.map(({ key, change }) => (
          <ChangeEntry key={key} change={change} desk={desk} />
        ))}
      </ol>
      <MoreRows list={list} />
    </>
  );
}

/** Every change that somebody made by hand after the leads wrote, for the two people who run the bid (C-10). */
export function ChangeTracePanel({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t } = useTranslation();
  const reader = useReader();
  return (
    <Panel title={t("changeTrace.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t(`changeTrace.body.${reader}`)}</p>
      <Disclosure title={t("changeTrace.open")}>
        <ChangeList tenderId={tenderId} desk={desk} />
      </Disclosure>
    </Panel>
  );
}
