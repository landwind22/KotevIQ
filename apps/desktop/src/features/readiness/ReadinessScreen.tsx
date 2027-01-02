import { useSuspenseQueries } from "@tanstack/react-query";
import { useDeferredValue, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { countingOf, decidingScore } from "../../bindings/gates";
import {
  type AuthorityDesk,
  type Department,
  GOOD_BP,
  INTERMEDIATE_BP,
  type PlainDate,
  type ReadinessDetail,
  type Requirement,
  type ScoreLine,
  type TenderId,
} from "../../bindings/schema";
import { ChangeTracePanel } from "../../shared/change-trace";
import { useApi, useNow, useSession } from "../../shared/core";
import { FlagAsWrong } from "../../shared/doubts";
import {
  asLanguage,
  formatCount,
  formatInstant,
  formatNames,
  formatPercent,
  formatPlainDate,
  formatShortDay,
  formatSignedDeltaBp,
  formatWeight,
  type Language,
  tenderToday,
} from "../../shared/i18n/format";
import { isBeforeSubmission } from "../../shared/missing-items";
import { VerdictChip } from "../../shared/ui/band";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip } from "../../shared/ui/chip";
import { Expiry } from "../../shared/ui/expiry";
import { Field, SelectInput, TextInput } from "../../shared/ui/field";
import { AlertIcon, BlockedIcon, GoIcon, NoGoIcon } from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { Panel } from "../../shared/ui/panel";
import { REQUIREMENT_STATUS_LOOK } from "../../shared/ui/requirement-status";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { ScrollFrame } from "../../shared/ui/scroll";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { BidRulesPanel } from "./BidRulesPanel";
import { CountingPanel } from "./CountingPanel";
import { DoubtsPanel } from "./DoubtsPanel";
import { GateRegister } from "./GateRegister";
import { MilestoneForm } from "./MilestoneForm";
import { MoveRequirementPanel } from "./MoveRequirementPanel";
import { OverridePanel } from "./OverridePanel";
import { SubmissionQualityPanel } from "./SubmissionQualityPanel";

type FocusFilter = "all" | "gates" | "expired" | "needs_action" | "met" | "superseded";

const superseding = (superseded: NonNullable<Requirement["superseded"]>) =>
  typeof superseded === "string" ? superseded : ("replaced" as const);

interface MatrixRow {
  requirement: Requirement;
  department: Department;
  ownerName: string | undefined;
  line: ScoreLine | undefined;
}

function TrendChart({ detail, desk, lng }: { detail: ReadinessDetail; desk: AuthorityDesk; lng: Language }) {
  const { t } = useTranslation();
  const session = useSession();
  const { trend } = detail;
  const { rule, score, others_basis_points } = desk.readiness;
  const { at_least_bp } = rule;
  const { of } = decidingScore(rule, score?.basis_points ?? null, others_basis_points);
  const marks = [INTERMEDIATE_BP, ...(at_least_bp > GOOD_BP ? [GOOD_BP] : []), at_least_bp];
  const width = 640;
  const height = 188;
  const padL = 56;
  const padR = 24;
  const padT = 18;
  const padB = 30;
  const plotW = width - padL - padR;
  const plotH = height - padT - padB;
  const yForBp = (bp: number) => padT + plotH * (1 - bp / 10_000);
  const xForIdx = (i: number) => (trend.length <= 1 ? padL + plotW / 2 : padL + (plotW * i) / (trend.length - 1));

  return (
    <Panel title={t("readiness.trendTitle")}>
      {trend.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("readiness.trendEmpty")}</p>
      ) : (
        <div className="flex flex-col gap-3">
          <ScrollFrame label={t("readiness.trendTitle")}>
            <svg
              role="img"
              aria-label={t(`readiness.trendCaption.${of}`, {
                lines: formatNames(
                  marks.map((bp) => formatPercent(bp, lng)),
                  lng,
                ),
              })}
              viewBox={`0 0 ${width} ${height}`}
              className="h-48 min-w-[560px] w-full max-w-3xl"
            >
              {[0, ...marks].map((bp) => {
                const y = yForBp(bp);
                return (
                  <g key={bp}>
                    <line
                      x1={padL}
                      x2={width - padR}
                      y1={y}
                      y2={y}
                      stroke={bp === 0 ? "var(--rule-strong)" : "var(--ink-2)"}
                      strokeWidth="1"
                      strokeDasharray={bp === 0 ? undefined : "4 3"}
                    />
                    <text x={padL - 8} y={y + 4} textAnchor="end" fontSize="12" fill="var(--ink-2)">
                      {formatPercent(bp, lng)}
                    </text>
                  </g>
                );
              })}
              {trend.length > 1 && (
                <polyline
                  fill="none"
                  stroke="var(--ink)"
                  strokeWidth="2"
                  points={trend.map((pt, i) => `${xForIdx(i)},${yForBp(pt.basis_points)}`).join(" ")}
                />
              )}
              {trend.map((pt, i) => {
                const x = xForIdx(i);
                const y = yForBp(pt.basis_points);
                const blocked = pt.gate_open > 0;
                const ptKey = `${pt.at}-${pt.label.kind}-${pt.label.kind === "snapshot" ? pt.label.number : "latest"}`;
                return (
                  <g key={ptKey}>
                    <circle
                      cx={x}
                      cy={y}
                      r="5"
                      fill={blocked ? "var(--sheet)" : "var(--go)"}
                      stroke={blocked ? "var(--nogo)" : "var(--ink)"}
                      strokeWidth="2"
                    />
                    <text x={x} y={height - 8} textAnchor="middle" fontSize="12" fill="var(--ink-2)">
                      {formatShortDay(pt.at, session.time_zone, lng)}
                    </text>
                  </g>
                );
              })}
            </svg>
          </ScrollFrame>
          <ol className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
            {trend.map((pt) => {
              const ptKey = `${pt.at}-${pt.label.kind}-${pt.label.kind === "snapshot" ? pt.label.number : "latest"}`;
              const ptLabel =
                pt.label.kind === "snapshot"
                  ? t("readiness.trendSnapshot", { n: formatCount(pt.label.number, lng) })
                  : t("readiness.trendLatestPass");
              return (
                <li key={ptKey} className="flex flex-col gap-0.5 border border-rule bg-paper px-3 py-2 text-xs">
                  <p className="font-semibold text-ink">
                    {formatPercent(pt.basis_points, lng)} · {formatShortDay(pt.at, session.time_zone, lng)}
                  </p>
                  <p className="text-ink-2">{ptLabel}</p>
                  <WhatMovedIt point={pt} latest={trend.at(-1)?.model} />
                  <p
                    className={`inline-flex items-center gap-1 font-semibold ${pt.gate_open > 0 ? "text-nogo" : "text-go"}`}
                  >
                    {pt.gate_open > 0 ? <BlockedIcon /> : <GoIcon />}
                    {pt.gate_open > 0
                      ? t("readiness.trendGateOpen", { count: pt.gate_open, n: formatCount(pt.gate_open, lng) })
                      : t("readiness.trendUnblocked")}
                  </p>
                </li>
              );
            })}
          </ol>
        </div>
      )}
    </Panel>
  );
}

type TrendPoint = ReadinessDetail["trend"][number];
const PARTS = ["work", "expired", "scope"] as const;

/** Why the score moved since the point before, and what it was made of (ADR-0082). */
function WhatMovedIt({ point, latest }: { point: TrendPoint; latest: number | undefined }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { change, counts, model } = point;
  const moved = change === null ? [] : PARTS.filter((part) => change[`${part}_bp`] !== 0);
  return (
    <>
      {model !== latest && <p className="text-ink-2">{t("readiness.trendOldFormula")}</p>}
      {change !== null && moved.length > 0 && (
        <ul className="text-ink">
          {moved.map((part) => (
            <li key={part}>
              {t(`readiness.trendChange.${part}`, { change: formatSignedDeltaBp(change[`${part}_bp`], lng) })}
            </li>
          ))}
        </ul>
      )}
      {counts !== null && (
        <p className="text-ink-2">
          {t("readiness.trendCounts", {
            met: formatCount(counts.answered, lng),
            partly: formatCount(counts.partly_answered, lng),
            open: formatCount(counts.unanswered, lng),
            missing: formatCount(counts.document_missing, lng),
          })}
        </p>
      )}
    </>
  );
}

const EXPIRED: ReadonlySet<ScoreLine["reason"]> = new Set([
  "met_but_evidence_expired",
  "partly_met_but_evidence_expired",
]);

function matchesFocus(row: MatrixRow, focus: FocusFilter): boolean {
  const isSuperseded = row.requirement.superseded !== null;
  if (focus === "superseded") return isSuperseded;
  if (isSuperseded) return false;
  if (focus === "all") return true;
  if (focus === "gates") return row.line?.blocks_gate === true;
  if (focus === "expired") return row.line !== undefined && EXPIRED.has(row.line.reason);
  if (focus === "met") return row.line?.score === "full";
  return row.line?.score !== "full" && countingOf(row.requirement).applies;
}

function MatrixTableRow({
  row,
  desk,
  today,
  lng,
}: {
  row: MatrixRow;
  desk: AuthorityDesk;
  today: PlainDate;
  lng: Language;
}) {
  const { t } = useTranslation();
  const { requirement, department, ownerName, line } = row;
  const blocks = line?.blocks_gate === true;
  const superseded = requirement.superseded;
  return (
    <tr className={`border-rule border-b align-top ${blocks ? "bg-nogo-wash" : ""}`}>
      <th scope="row" className={ROW_TH_CLASS}>
        <span className="block font-semibold">{t(`department.${department}`)}</span>
        {ownerName && <span className="block font-normal text-ink-2 text-xs">{ownerName}</span>}
      </th>
      <td className={TD_CLASS}>
        <div className="flex flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <SourceClauseButton
              docId={requirement.doc_id}
              page={requirement.page}
              label={t("sourceViewer.openShort", {
                clause: requirement.clause_ref ?? "?",
                page: formatCount(requirement.page, lng),
              })}
            />
            {blocks && (
              <span className="inline-flex items-center gap-1 font-semibold text-nogo text-xs">
                <BlockedIcon />
                {t("explain.gate")}
              </span>
            )}
            {superseded !== null && (
              <span className="inline-flex items-center gap-1 rounded-sm border border-mid bg-mid-wash px-1.5 py-0.5 font-semibold text-mid text-xs">
                <AlertIcon />
                {t(`readiness.superseded.${superseding(superseded)}`)}
              </span>
            )}
            {superseded === null && (
              <FlagAsWrong desk={desk} reqId={requirement.req_id} clause={requirement.clause_ref ?? "?"} />
            )}
          </div>
          <p className="max-w-[var(--prose-measure)]">{requirement.quote}</p>
        </div>
      </td>
      <td className={TD_CLASS}>
        <Chip wrap look={REQUIREMENT_STATUS_LOOK[requirement.status]}>
          {t(`requirementStatus.${requirement.status}`)}
        </Chip>
      </td>
      <td className={`${TD_CLASS} text-right`}>{formatWeight(requirement.weight, lng)}</td>
      <td className={`${TD_CLASS} ${line ? "whitespace-nowrap" : ""}`}>
        {line ? t(`score.${line.score}`) : countingOf(requirement).applies ? "–" : t("counting.notApplicable")}
      </td>
      <td className={`${TD_CLASS} text-xs`}>
        {line && <p className="font-medium text-sm">{t(`reason.${line.reason}`)}</p>}
        {requirement.override_reason ? (
          <p className="text-ink-2">{t("explain.authorityReason", { reason: requirement.override_reason })}</p>
        ) : requirement.evidence.length === 0 ? (
          <p className="text-ink-2">{t("explain.noEvidence")}</p>
        ) : (
          <ul className="text-ink-2">
            {requirement.evidence.map((e) => (
              <li key={e.evidence_id}>
                {t(`evidenceForm.${e.form}`)}
                {e.doc_date && `, ${t("explain.dated", { date: formatPlainDate(e.doc_date, lng) })}`}
                {e.expires_on && <Expiry on={e.expires_on} today={today} />}
              </li>
            ))}
          </ul>
        )}
      </td>
    </tr>
  );
}

function DocumentsAndMilestones({
  tenderId,
  detail,
  desk,
  lng,
}: {
  tenderId: TenderId;
  detail: ReadinessDetail;
  desk: AuthorityDesk;
  lng: Language;
}) {
  const { t } = useTranslation();
  const session = useSession();
  const { confirmed, status } = desk.tender;
  return (
    <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-[3fr_2fr]">
      <Panel title={t("readiness.documentsTitle")}>
        <DataTable caption={t("readiness.documentsTitle")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("readiness.docName")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("readiness.docKind")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("readiness.docPages")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("readiness.docReadability")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("readiness.docHash")}
              </th>
            </tr>
          </thead>
          <tbody>
            {detail.documents.map((doc) => (
              <tr key={doc.doc_id} className="border-rule border-b align-top">
                <th scope="row" className={ROW_TH_CLASS}>
                  {doc.file_name}
                </th>
                <td className={`${TD_CLASS} whitespace-nowrap`}>
                  {doc.kind === "addendum"
                    ? t("readiness.docKindValue.addendum", { n: formatCount(doc.addendum_no, lng) })
                    : t(`readiness.docKindValue.${doc.kind}`)}
                </td>
                <td className={`${TD_CLASS} text-right`}>{doc.pages === null ? "–" : formatCount(doc.pages, lng)}</td>
                <td className={`${TD_CLASS} text-xs`}>
                  <div className="flex flex-col gap-0.5">
                    <p>
                      {t("sourceViewer.readabilitySummary", {
                        scanned: t("sourceViewer.readabilityScanned", {
                          count: doc.readability.pages_scanned,
                          n: formatCount(doc.readability.pages_scanned, lng),
                        }),
                        unreadable: t("sourceViewer.readabilityUnreadable", {
                          count: doc.readability.pages_unreadable,
                          n: formatCount(doc.readability.pages_unreadable, lng),
                        }),
                      })}
                    </p>
                    {doc.readability.pages_unreadable > 0 && (
                      <p className="inline-flex items-center gap-1 font-semibold text-mid">
                        <AlertIcon />
                        {t("readiness.unreadableWarning", {
                          count: doc.readability.pages_unreadable,
                          n: formatCount(doc.readability.pages_unreadable, lng),
                        })}
                      </p>
                    )}
                  </div>
                </td>
                <td className={`${TD_CLASS} font-mono text-ink-2 text-xs`}>{doc.sha256.slice(0, 12)}</td>
              </tr>
            ))}
          </tbody>
        </DataTable>
      </Panel>

      <Panel title={t("readiness.milestonesTitle")}>
        {detail.milestones.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("readiness.noMilestones")}</p>
        ) : (
          <ul className="flex flex-col gap-2">
            {detail.milestones.map((m) => (
              <li key={m.milestone_id} className="flex flex-col gap-0.5 border border-rule bg-paper px-3 py-2 text-sm">
                <p className="font-medium">{m.label}</p>
                <p className="text-ink-2 text-xs">
                  {formatInstant(m.due_at, confirmed?.deadline.tz ?? session.time_zone, lng)}
                  {m.department && ` · ${t(`department.${m.department}`)}`}
                </p>
              </li>
            ))}
          </ul>
        )}
        {session.role === "authority" && confirmed && isBeforeSubmission(status) && (
          <MilestoneForm tenderId={tenderId} milestones={detail.milestones} deadline={confirmed.deadline} />
        )}
        <div className="border-rule-strong border-t pt-3">
          {detail.deadline_changes.length === 0 ? (
            <p className="text-ink-2 text-xs">{t("readiness.noDeadlineChanges")}</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {detail.deadline_changes.map((chg) => (
                <li
                  key={`${chg.changed_at}-${chg.to_at}`}
                  className="flex flex-col gap-1 border border-mid bg-mid-wash px-3 py-2 text-xs"
                >
                  <p className="font-semibold text-ink">
                    {t("readiness.deadlineChanged", {
                      at: formatShortDay(chg.changed_at, session.time_zone, lng),
                      from: formatInstant(chg.from_at, chg.from_tz, lng),
                      to: formatInstant(chg.to_at, chg.to_tz, lng),
                    })}
                  </p>
                  <p className="text-ink">{chg.reason ?? t("readiness.deadlineRevisedByAuthority")}</p>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Panel>
    </div>
  );
}

function ForecastAndAdvisory({ detail, desk, lng }: { detail: ReadinessDetail; desk: AuthorityDesk; lng: Language }) {
  const { t } = useTranslation();
  const { forecast, bid_advisory: advisory, expiring_evidence: expiring } = detail;
  const reqById = new Map(desk.requirements.map((r) => [r.req_id, r]));

  const riskLook =
    forecast.risk === "on_track"
      ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
      : forecast.risk === "at_risk"
        ? { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" }
        : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" };

  const advisoryLook =
    advisory.recommendation === "go_bid"
      ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
      : advisory.recommendation === "no_bid_watch"
        ? { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" }
        : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" };

  return (
    <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-2">
      <Panel
        title={t("readiness.forecastTitle")}
        headerAction={
          <Chip wrap look={riskLook}>
            {t(`readiness.forecastRisk.${forecast.risk}`)}
          </Chip>
        }
      >
        {forecast.velocity_bp_per_day === null ? (
          <p className="text-ink-2 text-sm">
            {t("readiness.forecastInsufficient", { n: formatCount(forecast.snapshots_used, lng) })}
          </p>
        ) : (
          <dl className="grid grid-cols-1 gap-2 sm:grid-cols-3">
            <div className="border border-rule bg-paper px-3 py-2 text-xs">
              <dt className="text-ink-2">{t("readiness.forecastVelocity")}</dt>
              <dd className="font-semibold text-sm">
                {t("readiness.forecastPerDay", { val: formatSignedDeltaBp(forecast.velocity_bp_per_day, lng) })}
              </dd>
            </div>
            <div className="border border-rule bg-paper px-3 py-2 text-xs">
              <dt className="text-ink-2">{t("readiness.forecastProjected")}</dt>
              <dd className="font-semibold text-sm">
                {forecast.projected_bp_at_deadline !== null
                  ? formatPercent(forecast.projected_bp_at_deadline, lng)
                  : "—"}
              </dd>
            </div>
            <div className="border border-rule bg-paper px-3 py-2 text-xs">
              <dt className="text-ink-2">{t("readiness.forecastDaysToGo")}</dt>
              <dd className="font-semibold text-sm">
                {forecast.estimated_days_to_go !== null ? formatCount(forecast.estimated_days_to_go, lng) : "—"}
              </dd>
            </div>
          </dl>
        )}
        {(desk.readiness.blocked || desk.readiness.open_critical > 0) && desk.readiness.score?.band === "go" && (
          <p className="text-ink-2 text-sm">{t("readiness.forecastGates")}</p>
        )}

        <div className="flex flex-col gap-1.5 border-rule border-t pt-3">
          <h3 className="font-semibold text-sm">{t("readiness.expiringTitle")}</h3>
          {expiring.length === 0 ? (
            <p className="text-ink-2 text-xs">{t("readiness.expiringEmpty")}</p>
          ) : (
            <ul className="flex flex-col gap-1.5 text-xs">
              {expiring.map((alert) => {
                const req = reqById.get(alert.req_id);
                return (
                  <li
                    key={`${alert.req_id}-${alert.evidence_id}`}
                    className={`flex flex-wrap items-center justify-between gap-2 border px-3 py-2 ${
                      alert.blocks_gate ? "border-nogo bg-nogo-wash" : "border-mid bg-mid-wash"
                    }`}
                  >
                    <span className="font-medium">
                      {req?.clause_ref ?? alert.req_id.slice(0, 8)}
                      {alert.blocks_gate ? ` · ${t("explain.gate")}` : ""}
                    </span>
                    <span className="font-semibold">
                      {alert.days_remaining < 0
                        ? t("readiness.expiringExpired", {
                            date: formatPlainDate(alert.expires_on, lng),
                            days: formatCount(Math.abs(alert.days_remaining), lng),
                          })
                        : t("readiness.expiringDays", {
                            date: formatPlainDate(alert.expires_on, lng),
                            days: formatCount(alert.days_remaining, lng),
                          })}
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </Panel>

      <Panel
        title={t("readiness.advisoryTitle")}
        headerAction={
          <Chip wrap look={advisoryLook}>
            {t(`readiness.advisoryRecommendation.${advisory.recommendation}`)}
          </Chip>
        }
      >
        <dl className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          {advisory.dimensions.map((dim) => (
            <div
              key={dim.code}
              className="flex items-center justify-between gap-2 border border-rule bg-paper px-3 py-2 text-xs"
            >
              <dt className="font-medium text-ink">{t(`readiness.advisoryDimensions.${dim.code}`)}</dt>
              <dd className="font-semibold text-ink-2">
                {dim.code === "historical_win_rate" &&
                advisory.historical_win_rate_bp !== null &&
                advisory.historical_win_ci_low_bp !== null &&
                advisory.historical_win_ci_high_bp !== null
                  ? t("readiness.advisoryHistoryCi", {
                      rate: formatPercent(advisory.historical_win_rate_bp, lng),
                      low: formatPercent(advisory.historical_win_ci_low_bp, lng),
                      high: formatPercent(advisory.historical_win_ci_high_bp, lng),
                      n: formatCount(advisory.historical_sample_size, lng),
                    })
                  : dim.code === "historical_win_rate"
                    ? t("readiness.advisoryHistorySuppressed", { n: formatCount(advisory.historical_sample_size, lng) })
                    : t(`readiness.advisoryStatus.${dim.status}`)}
              </dd>
            </div>
          ))}
        </dl>

        {advisory.counterfactuals.length > 0 && (
          <div className="flex flex-col gap-1.5 border-rule border-t pt-3">
            <h3 className="font-semibold text-sm">{t("readiness.advisoryCounterfactuals")}</h3>
            <ul className="flex flex-col gap-1 text-xs">
              {advisory.counterfactuals.map((cf) => {
                const req = reqById.get(cf.req_id);
                return (
                  <li
                    key={cf.req_id}
                    className="flex flex-wrap items-center justify-between gap-2 border border-rule bg-paper px-3 py-1.5"
                  >
                    <span className="font-medium">
                      {req
                        ? t("explain.clause", { clause: req.clause_ref ?? "?", page: formatCount(req.page, lng) })
                        : cf.req_id.slice(0, 8)}
                      {cf.blocks_gate ? ` · ${t("bucket.blocker")}` : ""}
                    </span>
                    <span className="font-mono font-semibold text-go">+{formatPercent(cf.score_impact_bp, lng)}</span>
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </Panel>
    </div>
  );
}

/** Full cross-department readiness compliance matrix, trend line, and tender pack audit. */
export function ReadinessScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const now = useNow();
  const [deptFilter, setDeptFilter] = useState<Department | "all">("all");
  const [focus, setFocus] = useState<FocusFilter>("all");
  const [search, setSearch] = useState("");
  const deferredDept = useDeferredValue(deptFilter);
  const deferredFocus = useDeferredValue(focus);
  const deferredSearch = useDeferredValue(search);
  const filtering = deferredDept !== deptFilter || deferredFocus !== focus || deferredSearch !== search;

  const [{ data: desk }, { data: detail }] = useSuspenseQueries({
    queries: [
      { queryKey: ["desk", tenderId], queryFn: () => api.authorityDesk({ tenderId }) },
      { queryKey: ["readiness-detail", tenderId], queryFn: () => api.readinessDetail({ tenderId }) },
    ],
  });

  const allRows = useMemo<MatrixRow[]>(() => {
    const sectionMap = new Map(desk.sections.map((s) => [s.section_id, s]));
    const people = new Map(desk.key_holders.map((k) => [k.key_id, k.person]));
    const lineMap = new Map<string, ScoreLine>();
    for (const sec of desk.readiness.sections) {
      for (const line of sec.lines) lineMap.set(line.req_id, line);
    }
    return desk.requirements.map((requirement) => {
      const sec = sectionMap.get(requirement.section_id);
      return {
        requirement,
        department: sec?.department ?? "core_technical",
        ownerName: sec ? people.get(sec.owner_key_id) : undefined,
        line: lineMap.get(requirement.req_id),
      };
    });
  }, [desk]);

  const filtered = useMemo(() => {
    const needle = deferredSearch.trim().toLowerCase();
    return allRows.filter((row) => {
      if (deferredDept !== "all" && row.department !== deferredDept) return false;
      if (!matchesFocus(row, deferredFocus)) return false;
      if (needle.length > 0) {
        const hay = `${row.requirement.clause_ref ?? ""} ${row.requirement.quote}`.toLowerCase();
        if (!hay.includes(needle)) return false;
      }
      return true;
    });
  }, [allRows, deferredDept, deferredFocus, deferredSearch]);

  const list = useFirstRows(filtered, { filter: `${deferredDept}/${deferredFocus}/${deferredSearch}` });
  const beforeSubmission = isBeforeSubmission(desk.tender.status);
  const live = filtered.map((row) => row.requirement).filter((requirement) => requirement.superseded === null);

  const today = tenderToday(now, desk.tender.confirmed?.deadline.tz);
  const { readiness } = desk;
  const score = decidingScore(readiness.rule, readiness.score?.basis_points ?? null, readiness.others_basis_points);

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-baseline justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="font-semibold text-2xl leading-tight">{t("readiness.title")}</h1>
          <p className="text-ink-2 text-sm">{desk.tender.title}</p>
        </div>
        <div className="flex items-center gap-3">
          <p className="flex items-baseline gap-2">
            <span className="text-ink-2 text-xs">{t(`desk.tiles.score.${score.of}`)}</span>
            <span className="font-display font-semibold text-2xl tracking-tight">
              {score.basisPoints === null ? "–" : formatPercent(score.basisPoints, lng)}
            </span>
          </p>
          <VerdictChip
            score={readiness.score}
            blocked={readiness.blocked}
            held={readiness.open_critical > 0}
            good={readiness.good}
          />
        </div>
      </header>

      <Countdown deadline={desk.tender.confirmed?.deadline ?? null} userZone={session.time_zone} />
      <BidRulesPanel tenderId={tenderId} desk={desk} />
      <GateRegister tenderId={tenderId} desk={desk} />
      <CountingPanel tenderId={tenderId} desk={desk} />
      <DoubtsPanel desk={desk} />
      <ChangeTracePanel tenderId={tenderId} desk={desk} />
      <SubmissionQualityPanel tenderId={tenderId} />
      <ForecastAndAdvisory detail={detail} desk={desk} lng={lng} />
      <TrendChart detail={detail} desk={desk} lng={lng} />

      <Panel
        title={t("readiness.matrixTitle")}
        subtitle={t("readiness.showingCount", {
          shown: formatCount(filtered.length, lng),
          total: formatCount(allRows.length, lng),
        })}
        busy={filtering}
        headerAction={
          <div className="flex flex-wrap items-end gap-3">
            <Field label={t("readiness.filterDepartment")}>
              <SelectInput value={deptFilter} onChange={(e) => setDeptFilter(e.target.value as Department | "all")}>
                <option value="all">{t("readiness.filterAllDepartments")}</option>
                {(["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"] as const).map((dept) => (
                  <option key={dept} value={dept}>
                    {t(`department.${dept}`)}
                  </option>
                ))}
              </SelectInput>
            </Field>
            <Field label={t("readiness.filterFocus")}>
              <SelectInput value={focus} onChange={(e) => setFocus(e.target.value as FocusFilter)}>
                <option value="all">{t("readiness.filterAll")}</option>
                <option value="gates">{t("readiness.filterGates")}</option>
                <option value="expired">{t("readiness.filterExpired")}</option>
                <option value="needs_action">{t("readiness.filterNeedsAction")}</option>
                <option value="met">{t("readiness.filterMet")}</option>
                <option value="superseded">{t("readiness.filterSuperseded")}</option>
              </SelectInput>
            </Field>
            <Field label={t("readiness.filterSearch")}>
              <TextInput
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("readiness.filterSearchPlaceholder")}
              />
            </Field>
          </div>
        }
      >
        {filtered.length === 0 ? (
          <p className="py-2 text-ink-2 text-sm">{t("readiness.noMatches")}</p>
        ) : (
          <DataTable caption={t("readiness.matrixTitle")}>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("readiness.colDepartment")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("readiness.colClause")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("readiness.colStatus")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("readiness.colWeight")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("readiness.colScore")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("readiness.colEvidence")}
                </th>
              </tr>
            </thead>
            <tbody>
              {list.rows.map((row) => (
                <MatrixTableRow key={row.requirement.req_id} row={row} desk={desk} today={today} lng={lng} />
              ))}
            </tbody>
          </DataTable>
        )}
        <MoreRows list={list} />
        {beforeSubmission && (
          <div>
            {session.role === "authority" && <OverridePanel tenderId={tenderId} requirements={live} />}
            <MoveRequirementPanel tenderId={tenderId} desk={desk} requirements={live} />
          </div>
        )}
      </Panel>

      <DocumentsAndMilestones tenderId={tenderId} detail={detail} desk={desk} lng={lng} />
    </div>
  );
}
