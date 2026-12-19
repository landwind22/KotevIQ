import { useSuspenseQuery } from "@tanstack/react-query";
import { useDeferredValue, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AuthorityDesk,
  Department,
  PlainDate,
  ReadinessDetail,
  Requirement,
  ScoreLine,
  TenderId,
} from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import {
  asLanguage,
  formatCount,
  formatInstant,
  formatPercent,
  formatPlainDate,
  formatShortDay,
  formatWeight,
  type Language,
  tenderToday,
} from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip } from "../../shared/ui/chip";
import { Expiry } from "../../shared/ui/expiry";
import { AlertIcon, BlockedIcon, GoIcon } from "../../shared/ui/icons";
import { REQUIREMENT_STATUS_LOOK } from "../../shared/ui/requirement-status";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";

type FocusFilter = "all" | "gates" | "expired" | "needs_action" | "met" | "superseded";

interface MatrixRow {
  requirement: Requirement;
  department: Department;
  ownerName: string | undefined;
  line: ScoreLine | undefined;
}

function TrendChart({ detail, desk, lng }: { detail: ReadinessDetail; desk: AuthorityDesk; lng: Language }) {
  const { t } = useTranslation();
  const session = useSession();
  const headingId = useId();
  const { trend } = detail;
  const { go_bp, intermediate_bp } = desk.readiness.thresholds;
  const width = 640;
  const height = 180;
  const padL = 44;
  const padR = 20;
  const padT = 16;
  const padB = 28;
  const plotW = width - padL - padR;
  const plotH = height - padT - padB;
  const yForBp = (bp: number) => padT + plotH * (1 - bp / 10_000);
  const xForIdx = (i: number) => (trend.length <= 1 ? padL + plotW / 2 : padL + (plotW * i) / (trend.length - 1));

  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <h2 id={headingId} className="mb-3 font-semibold text-lg">
        {t("readiness.trendTitle")}
      </h2>
      {trend.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("readiness.trendEmpty")}</p>
      ) : (
        <div className="flex flex-col gap-3">
          <div className="overflow-x-auto">
            <svg
              role="img"
              aria-label={t("readiness.trendCaption")}
              viewBox={`0 0 ${width} ${height}`}
              className="h-44 w-full max-w-3xl"
            >
              {[0, intermediate_bp, go_bp].map((bp) => {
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
                    <text x={padL - 6} y={y + 4} textAnchor="end" fontSize="11" fill="var(--ink-2)">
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
                return (
                  <g key={`${pt.at}-${pt.label}`}>
                    <circle
                      cx={x}
                      cy={y}
                      r="5"
                      fill={blocked ? "var(--sheet)" : "var(--go)"}
                      stroke={blocked ? "var(--nogo)" : "var(--ink)"}
                      strokeWidth="2"
                    />
                    <text x={x} y={height - 8} textAnchor="middle" fontSize="11" fill="var(--ink-2)">
                      {formatShortDay(pt.at, session.time_zone, lng)}
                    </text>
                  </g>
                );
              })}
            </svg>
          </div>
          <ol className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
            {trend.map((pt) => (
              <li key={`${pt.at}-${pt.label}`} className="border border-rule bg-paper px-3 py-2 text-xs">
                <p className="font-semibold text-ink">
                  {formatPercent(pt.basis_points, lng)} · {formatShortDay(pt.at, session.time_zone, lng)}
                </p>
                <p className="text-ink-2">{pt.label}</p>
                <p
                  className={`inline-flex items-center gap-1 font-semibold ${pt.gate_open > 0 ? "text-nogo" : "text-go"}`}
                >
                  {pt.gate_open > 0 ? <BlockedIcon /> : <GoIcon />}
                  {pt.gate_open > 0
                    ? t("readiness.trendGateOpen", { count: pt.gate_open, n: formatCount(pt.gate_open, lng) })
                    : t("readiness.trendUnblocked")}
                </p>
              </li>
            ))}
          </ol>
        </div>
      )}
    </section>
  );
}

function matchesFocus(row: MatrixRow, focus: FocusFilter): boolean {
  const isSuperseded = row.requirement.superseded !== null;
  if (focus === "superseded") return isSuperseded;
  if (isSuperseded) return false;
  if (focus === "all") return true;
  if (focus === "gates") return row.line?.blocks_gate === true;
  if (focus === "expired") return row.line?.reason === "met_but_evidence_expired";
  if (focus === "met") return row.line?.score === "full";
  return row.line?.score !== "full";
}

function MatrixTableRow({ row, today, lng }: { row: MatrixRow; today: PlainDate; lng: Language }) {
  const { t } = useTranslation();
  const { requirement, department, ownerName, line } = row;
  const blocks = line?.blocks_gate === true;
  const superseded = requirement.superseded;
  return (
    <tr className={`border-rule border-b align-top ${blocks ? "bg-nogo-wash" : ""}`}>
      <td className="py-2.5 pr-3">
        <span className="block font-semibold">{t(`department.${department}`)}</span>
        {ownerName && <span className="block text-ink-2 text-xs">{ownerName}</span>}
      </td>
      <td className="py-2.5 pr-3">
        <div className="mb-1 flex flex-wrap items-center gap-2">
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
              {superseded === "withdrawn" ? t("readiness.supersededWithdrawn") : t("readiness.supersededReplaced")}
            </span>
          )}
        </div>
        <p className="max-w-[60ch]">{requirement.quote}</p>
      </td>
      <td className="py-2.5 pr-3">
        <Chip look={REQUIREMENT_STATUS_LOOK[requirement.status]}>{t(`requirementStatus.${requirement.status}`)}</Chip>
      </td>
      <td className="py-2.5 pr-3 text-right">{formatWeight(requirement.weight, lng)}</td>
      <td className="py-2.5 pr-3 whitespace-nowrap">{line ? t(`score.${line.score}`) : "–"}</td>
      <td className="py-2.5 text-xs">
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

function DocumentsAndMilestones({ detail, lng }: { detail: ReadinessDetail; lng: Language }) {
  const { t } = useTranslation();
  const session = useSession();
  const docsId = useId();
  const msId = useId();
  return (
    <div className="grid grid-cols-1 gap-5 xl:grid-cols-[3fr_2fr]">
      <section aria-labelledby={docsId} className="min-w-0 border border-rule-strong bg-sheet p-4">
        <h2 id={docsId} className="mb-3 font-semibold text-lg">
          {t("readiness.documentsTitle")}
        </h2>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("readiness.docName")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("readiness.docKind")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("readiness.docPages")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("readiness.docReadability")}
                </th>
                <th scope="col" className="py-2 font-medium">
                  {t("readiness.docHash")}
                </th>
              </tr>
            </thead>
            <tbody>
              {detail.documents.map((doc) => (
                <tr key={doc.doc_id} className="border-rule border-b align-top">
                  <td className="py-2 pr-3 font-medium">{doc.file_name}</td>
                  <td className="py-2 pr-3 whitespace-nowrap">
                    {doc.kind === "addendum"
                      ? t("readiness.docKindValue.addendum", { n: formatCount(doc.addendum_no, lng) })
                      : t(`readiness.docKindValue.${doc.kind}`)}
                  </td>
                  <td className="py-2 pr-3 text-right">{doc.pages === null ? "–" : formatCount(doc.pages, lng)}</td>
                  <td className="py-2 pr-3 text-xs">
                    <p>
                      {t("sourceViewer.readabilitySummary", {
                        count: doc.readability.pages_scanned,
                        scanned: formatCount(doc.readability.pages_scanned, lng),
                        unreadable: formatCount(doc.readability.pages_unreadable, lng),
                      })}
                    </p>
                    {doc.readability.pages_unreadable > 0 && (
                      <p className="mt-0.5 inline-flex items-center gap-1 font-semibold text-mid">
                        <AlertIcon />
                        {t("readiness.unreadableWarning", {
                          count: doc.readability.pages_unreadable,
                          n: formatCount(doc.readability.pages_unreadable, lng),
                        })}
                      </p>
                    )}
                  </td>
                  <td className="py-2 font-mono text-ink-2 text-xs">{doc.sha256.slice(0, 12)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section aria-labelledby={msId} className="min-w-0 border border-rule-strong bg-sheet p-4">
        <h2 id={msId} className="mb-3 font-semibold text-lg">
          {t("readiness.milestonesTitle")}
        </h2>
        {detail.milestones.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("readiness.noMilestones")}</p>
        ) : (
          <ul className="mb-4 flex flex-col gap-2">
            {detail.milestones.map((m) => (
              <li key={m.milestone_id} className="border border-rule bg-paper px-3 py-2 text-sm">
                <p className="font-medium">{m.label}</p>
                <p className="text-ink-2 text-xs">
                  {formatInstant(m.due_at, session.time_zone, lng)}
                  {m.department && ` · ${t(`department.${m.department}`)}`}
                </p>
              </li>
            ))}
          </ul>
        )}
        <div className="border-rule-strong border-t pt-3">
          {detail.deadline_changes.length === 0 ? (
            <p className="text-ink-2 text-xs">{t("readiness.noDeadlineChanges")}</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {detail.deadline_changes.map((chg) => (
                <li key={`${chg.changed_at}-${chg.to_at}`} className="border border-mid bg-mid-wash px-3 py-2 text-xs">
                  <p className="font-semibold text-ink">
                    {t("readiness.deadlineChanged", {
                      at: formatShortDay(chg.changed_at, session.time_zone, lng),
                      from: formatInstant(chg.from_at, chg.from_tz, lng),
                      to: formatInstant(chg.to_at, chg.to_tz, lng),
                    })}
                  </p>
                  <p className="mt-1 text-ink">{chg.reason}</p>
                </li>
              ))}
            </ul>
          )}
        </div>
      </section>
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
  const matrixHeadingId = useId();
  const [deptFilter, setDeptFilter] = useState<Department | "all">("all");
  const [focus, setFocus] = useState<FocusFilter>("all");
  const [search, setSearch] = useState("");
  const deferredDept = useDeferredValue(deptFilter);
  const deferredFocus = useDeferredValue(focus);
  const deferredSearch = useDeferredValue(search);
  const filtering = deferredDept !== deptFilter || deferredFocus !== focus || deferredSearch !== search;

  const { data: desk } = useSuspenseQuery({
    queryKey: ["desk", tenderId],
    queryFn: () => api.authorityDesk({ tenderId }),
  });
  const { data: detail } = useSuspenseQuery({
    queryKey: ["readiness-detail", tenderId],
    queryFn: () => api.readinessDetail({ tenderId }),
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

  const today = tenderToday(now, desk.tender.confirmed?.deadline.tz);
  const overall = desk.readiness.score === null ? "–" : formatPercent(desk.readiness.score.basis_points, lng);

  return (
    <div className="flex flex-col gap-5">
      <header className="flex flex-wrap items-baseline justify-between gap-3">
        <div>
          <h1 className="font-semibold text-2xl leading-tight">{t("readiness.title")}</h1>
          <p className="text-ink-2 text-sm">{desk.tender.title}</p>
        </div>
        <div className="flex items-center gap-3">
          <span className="font-semibold text-2xl">{overall}</span>
          <VerdictChip score={desk.readiness.score} blocked={desk.readiness.blocked} />
        </div>
      </header>

      <Countdown deadline={desk.tender.confirmed?.deadline ?? null} userZone={session.time_zone} />
      <TrendChart detail={detail} desk={desk} lng={lng} />

      <section
        aria-labelledby={matrixHeadingId}
        aria-busy={filtering}
        className="border border-rule-strong bg-sheet p-4"
      >
        <div className="mb-4 flex flex-wrap items-end justify-between gap-3">
          <div>
            <h2 id={matrixHeadingId} className="font-semibold text-lg">
              {t("readiness.matrixTitle")}
            </h2>
            <p className="text-ink-2 text-xs">
              {t("readiness.showingCount", {
                shown: formatCount(filtered.length, lng),
                total: formatCount(allRows.length, lng),
              })}
            </p>
          </div>
          <div className="flex flex-wrap items-end gap-3">
            <label className="flex flex-col gap-1 text-xs">
              <span className="text-ink-2">{t("readiness.filterDepartment")}</span>
              <select
                value={deptFilter}
                onChange={(e) => setDeptFilter(e.target.value as Department | "all")}
                className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
              >
                <option value="all">{t("readiness.filterAllDepartments")}</option>
                {(["qa_qc", "hse", "finance", "core_technical", "legal_hr_national_content"] as const).map((dept) => (
                  <option key={dept} value={dept}>
                    {t(`department.${dept}`)}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="text-ink-2">{t("readiness.filterFocus")}</span>
              <select
                value={focus}
                onChange={(e) => setFocus(e.target.value as FocusFilter)}
                className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
              >
                <option value="all">{t("readiness.filterAll")}</option>
                <option value="gates">{t("readiness.filterGates")}</option>
                <option value="expired">{t("readiness.filterExpired")}</option>
                <option value="needs_action">{t("readiness.filterNeedsAction")}</option>
                <option value="met">{t("readiness.filterMet")}</option>
                <option value="superseded">{t("readiness.filterSuperseded")}</option>
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="text-ink-2">{t("readiness.filterSearch")}</span>
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("readiness.filterSearchPlaceholder")}
                className="min-h-8 rounded-sm border border-rule-strong bg-paper px-2 text-sm"
              />
            </label>
          </div>
        </div>

        {filtered.length === 0 ? (
          <p className="py-4 text-ink-2 text-sm">{t("readiness.noMatches")}</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-sm">
              <thead className="border-rule-strong border-b text-ink-2">
                <tr>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    {t("readiness.colDepartment")}
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    {t("readiness.colClause")}
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    {t("readiness.colStatus")}
                  </th>
                  <th scope="col" className="py-2 pr-3 text-right font-medium">
                    {t("readiness.colWeight")}
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    {t("readiness.colScore")}
                  </th>
                  <th scope="col" className="py-2 font-medium">
                    {t("readiness.colEvidence")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((row) => (
                  <MatrixTableRow key={row.requirement.req_id} row={row} today={today} lng={lng} />
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <DocumentsAndMilestones detail={detail} lng={lng} />
    </div>
  );
}
