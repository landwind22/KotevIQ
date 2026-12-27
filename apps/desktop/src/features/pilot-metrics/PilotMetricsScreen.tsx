import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ExportFormat, PilotMetrics, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import {
  asLanguage,
  formatCount,
  formatFixed,
  formatHundredths,
  formatPercent,
  formatPlainDate,
  formatSignedDeltaBp,
  type Language,
} from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { Field, SelectInput, TextArea } from "../../shared/ui/field";
import { AlertIcon, BlockedIcon, GoIcon, LockIcon, NoGoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { ImportEvalReport } from "./ImportEvalReport";

function downloadBundle(filename: string, mime: string, content: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

/** Largest-remainder allocation guaranteeing exact 100% sum across all 3 segments. */
function allocatePercentages(forgotten: number, known: number, notUseful: number): [number, number, number] {
  const total = forgotten + known + notUseful;
  if (total <= 0) return [0, 0, 0];
  const raw: [number, number, number] = [(forgotten * 100) / total, (known * 100) / total, (notUseful * 100) / total];
  const floors: [number, number, number] = [Math.floor(raw[0]), Math.floor(raw[1]), Math.floor(raw[2])];
  const remainder = 100 - (floors[0] + floors[1] + floors[2]);
  const order: { i: 0 | 1 | 2; frac: number }[] = (
    [
      { i: 0, frac: raw[0] - floors[0] },
      { i: 1, frac: raw[1] - floors[1] },
      { i: 2, frac: raw[2] - floors[2] },
    ] as { i: 0 | 1 | 2; frac: number }[]
  ).sort((a, b) => b.frac - a.frac || a.i - b.i);
  for (let k = 0; k < remainder; k += 1) {
    const slot = order[k];
    if (slot) floors[slot.i] += 1;
  }
  return floors;
}

function UsefulForgottenSection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  const patternBase = useId();
  const hatchId = `${patternBase}-hatch`;
  const dotId = `${patternBase}-dot`;
  return (
    <Panel title={t("pilot.usefulTitle")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("pilot.usefulSubtitle")}</p>
      <p className="flex flex-wrap items-center gap-4 text-ink-2 text-xs">
        <span className="inline-flex items-center gap-1.5">
          <svg aria-hidden="true" width="16" height="10" viewBox="0 0 16 10" className="border border-rule-strong">
            <rect width="16" height="10" fill="var(--go)" />
            <path d="M-2 10 L8 0 M4 10 L14 0 M10 10 L20 0" stroke="var(--paper)" strokeWidth="1.5" />
          </svg>
          {t("pilot.legendForgotten")}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span aria-hidden="true" className="inline-block h-2.5 w-4 border border-rule-strong bg-ink" />
          {t("pilot.legendKnown")}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <svg aria-hidden="true" width="16" height="10" viewBox="0 0 16 10" className="border border-rule-strong">
            <rect width="16" height="10" fill="var(--paper)" />
            <circle cx="4" cy="5" r="1.2" fill="var(--ink-2)" />
            <circle cx="12" cy="5" r="1.2" fill="var(--ink-2)" />
          </svg>
          {t("pilot.legendNotUseful")}
        </span>
      </p>
      <DataTable caption={t("pilot.usefulTitle")}>
        <thead className="border-rule-strong border-b text-ink-2">
          <tr>
            <th scope="col" className={TH_CLASS}>
              {t("pilot.colDept")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("pilot.colForgotten")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("pilot.colKnown")}
            </th>
            <th scope="col" className={`${TH_CLASS} text-right`}>
              {t("pilot.colNotUseful")}
            </th>
            <th scope="col" className={`${TH_CLASS} w-60`}>
              {t("pilot.colShare")}
            </th>
          </tr>
        </thead>
        <tbody>
          {metrics.useful_forgotten.map((row) => {
            const total = Math.max(1, row.total_rated);
            const [forgottenPct, knownPct, notUsefulPct] = allocatePercentages(
              row.useful_forgotten,
              row.useful_known,
              row.not_useful,
            );
            const usefulBp = Math.floor(((row.useful_forgotten + row.useful_known) * 10_000) / total);
            const deptName = t(`department.${row.department}`);
            return (
              <tr key={row.department} className="border-rule border-b align-top">
                <th scope="row" className={ROW_TH_CLASS}>
                  {deptName}
                </th>
                <td className={`${TD_CLASS} text-right font-semibold text-go`}>
                  <span className="inline-flex items-center justify-end gap-1">
                    <GoIcon />
                    {formatCount(row.useful_forgotten, lng)}
                  </span>
                </td>
                <td className={`${TD_CLASS} text-right`}>{formatCount(row.useful_known, lng)}</td>
                <td className={`${TD_CLASS} text-right text-ink-2`}>{formatCount(row.not_useful, lng)}</td>
                <td className={TD_CLASS}>
                  <div className="flex flex-col gap-1">
                    <div className="flex items-center gap-2">
                      <svg
                        role="img"
                        aria-label={t("pilot.barAriaLabel", {
                          dept: deptName,
                          forgottenPct,
                          forgotten: row.useful_forgotten,
                          knownPct,
                          known: row.useful_known,
                          notUsefulPct,
                          notUseful: row.not_useful,
                        })}
                        viewBox="0 0 100 10"
                        preserveAspectRatio="none"
                        className="h-3 flex-1 border border-rule-strong bg-paper"
                      >
                        <defs>
                          <pattern
                            id={`${hatchId}-${row.department}`}
                            width="6"
                            height="6"
                            patternUnits="userSpaceOnUse"
                            patternTransform="rotate(45)"
                          >
                            <rect width="6" height="6" fill="var(--go)" />
                            <line x1="0" y1="0" x2="0" y2="6" stroke="var(--paper)" strokeWidth="2" />
                          </pattern>
                          <pattern id={`${dotId}-${row.department}`} width="5" height="5" patternUnits="userSpaceOnUse">
                            <rect width="5" height="5" fill="var(--paper)" />
                            <circle cx="2.5" cy="2.5" r="0.9" fill="var(--ink-2)" />
                          </pattern>
                        </defs>
                        <rect
                          x="0"
                          y="0"
                          width={forgottenPct}
                          height="10"
                          fill={`url(#${hatchId}-${row.department})`}
                        />
                        <rect x={forgottenPct} y="0" width={knownPct} height="10" fill="var(--ink)" />
                        <rect
                          x={forgottenPct + knownPct}
                          y="0"
                          width={notUsefulPct}
                          height="10"
                          fill={`url(#${dotId}-${row.department})`}
                        />
                      </svg>
                      <span className="min-w-14 text-right font-semibold text-xs">{formatPercent(usefulBp, lng)}</span>
                    </div>
                    <span className="text-ink-2 text-xs">
                      {t("pilot.segmentBreakdown", { forgottenPct, knownPct })}
                    </span>
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </DataTable>
    </Panel>
  );
}

function EvaluatorAgreementSection({
  tenderId,
  metrics,
  lng,
}: {
  tenderId: TenderId;
  metrics: PilotMetrics;
  lng: Language;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [format, setFormat] = useState<ExportFormat>("csv");
  const [payload, setPayload] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const importMutation = useMutation({
    mutationFn: () => api.importEvaluatorScorecards({ format, payload }),
    onSuccess: (res) => {
      setErrorMsg(null);
      setPayload("");
      setNotice(
        t("pilot.importSuccess", {
          imported: formatCount(res.imported, lng),
          total: formatCount(res.total_scorecards, lng),
        }),
      );
      void queryClient.invalidateQueries({ queryKey: ["pilot-metrics", tenderId] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("pilot.importFailed"));
    },
  });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (payload.trim()) importMutation.mutate();
  };

  const s = metrics.evaluator_summary;
  const kappaDisplay =
    s.cohens_kappa_thousandths !== null
      ? formatFixed(s.cohens_kappa_thousandths / 1000, 3, lng)
      : t("pilot.notApplicable");

  return (
    <Panel title={t("pilot.agreementTitle")}>
      {s.tender_count > 0 && (
        <p className="border border-rule bg-paper px-3 py-2 font-mono text-ink text-xs">
          {t("pilot.agreementSummary", {
            n: formatCount(s.tender_count, lng),
            mae: formatPercent(s.mean_abs_delta_bp, lng),
            bias: formatSignedDeltaBp(s.signed_bias_bp, lng),
            gates: formatCount(s.gates_matched_count, lng),
            kappa: kappaDisplay,
          })}
        </p>
      )}
      {metrics.evaluator_agreement.length > 0 && (
        <DataTable caption={t("pilot.agreementTitle")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colTender")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colRail")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colBlind")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colDelta")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colGatesMatch")}
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.evaluator_agreement.map((row) => (
              <tr key={row.tender_label} className="border-rule border-b align-top">
                <th scope="row" className={ROW_TH_CLASS}>
                  {row.tender_label}
                </th>
                <td className={TD_CLASS}>
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold">{formatPercent(row.rail_basis_points, lng)}</span>
                    <VerdictChip score={{ basis_points: row.rail_basis_points, band: row.rail_band }} blocked={false} />
                  </div>
                </td>
                <td className={TD_CLASS}>
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold">{formatPercent(row.blind_evaluator_basis_points, lng)}</span>
                    <VerdictChip
                      score={{ basis_points: row.blind_evaluator_basis_points, band: row.blind_evaluator_band }}
                      blocked={false}
                    />
                  </div>
                </td>
                <td className={`${TD_CLASS} text-right font-mono text-xs`}>{formatSignedDeltaBp(row.delta_bp, lng)}</td>
                <td className={TD_CLASS}>
                  <Chip
                    wrap
                    look={
                      row.gates_matched
                        ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                        : { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" }
                    }
                  >
                    {row.gates_matched ? t("pilot.gatesAgreed") : t("pilot.gatesDisagreed")}
                  </Chip>
                </td>
              </tr>
            ))}
          </tbody>
        </DataTable>
      )}
      <form onSubmit={submit} className="flex flex-col gap-3 border-rule border-t pt-3">
        <h3 className="font-semibold text-sm">{t("pilot.importScorecardsTitle")}</h3>
        <div className="flex flex-wrap items-end gap-3">
          <Field label={t("pilot.importFormatLabel")}>
            <SelectInput value={format} onChange={(e) => setFormat(e.target.value as ExportFormat)}>
              <option value="csv">CSV</option>
              <option value="json">JSON</option>
            </SelectInput>
          </Field>
          <Button type="submit" disabled={importMutation.isPending || payload.trim().length === 0}>
            {t("pilot.importSubmit")}
          </Button>
        </div>
        <Field label={t("pilot.importPayloadLabel")}>
          <TextArea
            rows={2}
            value={payload}
            onChange={(e) => setPayload(e.target.value)}
            placeholder={t("pilot.importPayloadPlaceholder")}
          />
        </Field>
        <StatusRegion tone="go" message={notice} />
        <InlineAlert message={errorMsg} />
      </form>
    </Panel>
  );
}

function OperationalAndTelemetrySection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  const ops = metrics.operational_analytics;
  return (
    <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-2">
      <Panel title={t("pilot.opsAnalyticsTitle")}>
        <dl className="grid grid-cols-2 gap-3 text-xs">
          <div className="border border-rule bg-paper p-3">
            <dt className="text-ink-2">{t("pilot.opsReminderSla")}</dt>
            <dd className="font-semibold text-base">
              {ops.reminder_sla.on_time_bp !== null
                ? formatPercent(ops.reminder_sla.on_time_bp, lng)
                : t("pilot.notApplicable")}
            </dd>
          </div>
          <div className="border border-rule bg-paper p-3">
            <dt className="text-ink-2">{t("pilot.opsPolishAccept")}</dt>
            <dd className="font-semibold text-base">
              {ops.polish_roi.accept_rate_bp !== null
                ? formatPercent(ops.polish_roi.accept_rate_bp, lng)
                : t("pilot.notApplicable")}
            </dd>
          </div>
          <div className="border border-rule bg-paper p-3">
            <dt className="text-ink-2">{t("pilot.opsOverrideRatio")}</dt>
            <dd
              className={`font-semibold text-base ${ops.automation_hygiene.high_override_warning ? "text-nogo" : "text-ink"}`}
            >
              {formatPercent(ops.automation_hygiene.override_ratio_bp, lng)}
            </dd>
          </div>
          <div className="border border-rule bg-paper p-3">
            <dt className="text-ink-2">{t("pilot.opsRapidAccept")}</dt>
            <dd
              className={`font-semibold text-base ${ops.automation_hygiene.rapid_accept_warning ? "text-mid" : "text-ink"}`}
            >
              {formatCount(ops.automation_hygiene.max_rapid_accept_streak, lng)}
            </dd>
          </div>
        </dl>
      </Panel>

      <Panel title={t("pilot.telemetryTitle")}>
        {metrics.ai_telemetry.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("pilot.telemetryEmpty")}</p>
        ) : (
          <DataTable caption={t("pilot.telemetryTitle")}>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("pilot.colModel")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("pilot.colOperation")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colInvocations")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colLatency")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colTokens")}
                </th>
              </tr>
            </thead>
            <tbody>
              {metrics.ai_telemetry.map((row) => (
                <tr key={`${row.model_name}-${row.operation_name}`} className="border-rule border-b align-top">
                  <th scope="row" className={`${ROW_TH_CLASS} font-mono text-xs`}>
                    {row.model_name}
                  </th>
                  <td className={`${TD_CLASS} font-mono text-xs`}>{row.operation_name}</td>
                  <td className={`${TD_CLASS} text-right`}>
                    {formatCount(row.invocations, lng)} / {formatCount(row.errors, lng)}
                  </td>
                  <td className={`${TD_CLASS} text-right font-mono text-xs`}>
                    {formatCount(row.p50_duration_ms, lng)} / {formatCount(row.p95_duration_ms, lng)}
                  </td>
                  <td className={`${TD_CLASS} text-right font-mono text-xs`}>
                    {formatCount(row.total_input_tokens, lng)} / {formatCount(row.total_output_tokens, lng)}
                  </td>
                </tr>
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>
    </div>
  );
}

/** Honest pilot telemetry: synthetic disclosure, FR-105 ratings, FR-100 agreement, CPU ledger, AIBOM, signed exports. */
export function PilotMetricsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const isAuthority = useSession().role === "authority";
  const [exportNotice, setExportNotice] = useState<string | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);

  const { data: metrics } = useSuspenseQuery({
    queryKey: ["pilot-metrics", tenderId],
    queryFn: () => api.pilotMetrics({ tenderId }),
  });

  const exportMutation = useMutation({
    mutationFn: (format: ExportFormat) => api.exportAnalyticsBundle({ tenderId, format }),
    onSuccess: (bundle) => {
      const mime = bundle.format === "json" ? "application/json;charset=utf-8" : "text/csv;charset=utf-8";
      const fileContent =
        bundle.format === "json"
          ? JSON.stringify(bundle, null, 2)
          : `${bundle.payload}\n# sha256=${bundle.payload_sha256}\n# signature_ed25519_hex=${bundle.signature_hex}\n`;
      downloadBundle(`koteviq-analytics-${tenderId.slice(0, 8)}.${bundle.format}`, mime, fileContent);
      setExportError(null);
      setExportNotice(
        t("pilot.exportDone", { fmt: bundle.format.toUpperCase(), hash: bundle.payload_sha256.slice(0, 12) }),
      );
    },
    onError: () => {
      setExportNotice(null);
      setExportError(t("pilot.exportFailed"));
    },
  });

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="font-semibold text-2xl leading-tight">{t("pilot.title")}</h1>
          <Chip
            wrap
            look={
              metrics.dataset_kind === "synthetic"
                ? { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
                : { icon: GoIcon, className: "text-go bg-go-wash border-go" }
            }
          >
            {metrics.dataset_kind === "synthetic" ? t("pilot.syntheticBadge") : t("pilot.pilotBadge")}
          </Chip>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" disabled={exportMutation.isPending} onClick={() => exportMutation.mutate("json")}>
            {t("pilot.exportJsonButton")}
          </Button>
          <Button type="button" disabled={exportMutation.isPending} onClick={() => exportMutation.mutate("csv")}>
            {t("pilot.exportCsvButton")}
          </Button>
        </div>
      </header>

      <StatusRegion tone="go" message={exportNotice} />
      <InlineAlert message={exportError} />

      <div className="border border-mid bg-mid-wash px-4 py-3 text-ink text-sm">
        <p className="max-w-[var(--prose-measure)]">{metrics.dataset_note}</p>
      </div>

      {metrics.useful_forgotten.length > 0 && <UsefulForgottenSection metrics={metrics} lng={lng} />}

      <Panel title={t("pilot.roiRollupTitle")}>
        {metrics.suppressed_roi_cohorts > 0 && (
          <p className="text-ink-2 text-xs">
            {t("pilot.roiRollupSuppressed", { n: formatCount(metrics.suppressed_roi_cohorts, lng) })}
          </p>
        )}
        {metrics.dept_roi_rollups.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("pilot.roiRollupEmpty")}</p>
        ) : (
          <DataTable caption={t("pilot.roiRollupTitle")}>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("pilot.colQuarter")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("pilot.colDept")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colTenders")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colForgotten")}
                </th>
                <th scope="col" className={`${TH_CLASS} text-right`}>
                  {t("pilot.colKnown")}
                </th>
              </tr>
            </thead>
            <tbody>
              {metrics.dept_roi_rollups.map((row) => (
                <tr key={`${row.quarter}-${row.department}`} className="border-rule border-b align-top">
                  <th scope="row" className={ROW_TH_CLASS}>
                    {row.quarter}
                  </th>
                  <td className={TD_CLASS}>{t(`department.${row.department}`)}</td>
                  <td className={`${TD_CLASS} text-right`}>{formatCount(row.tender_count, lng)}</td>
                  <td className={`${TD_CLASS} text-right font-semibold text-go`}>
                    {formatCount(row.useful_forgotten, lng)}
                  </td>
                  <td className={`${TD_CLASS} text-right`}>{formatCount(row.useful_known, lng)}</td>
                </tr>
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>

      <EvaluatorAgreementSection tenderId={tenderId} metrics={metrics} lng={lng} />
      <OperationalAndTelemetrySection metrics={metrics} lng={lng} />

      <Panel title={t("pilot.benchTitle")}>
        <DataTable caption={t("pilot.benchTitle")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colFixture")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colDataset")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colMode")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colWrongMet")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colDecoys")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colCalibration")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colSpeed")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colRss")}
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.benchmark_runs.map((run, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: rows hold no state, and one report can be imported twice.
              <BenchmarkRunRow key={index} run={run} lng={lng} />
            ))}
          </tbody>
        </DataTable>
        {isAuthority && <ImportEvalReport tenderId={tenderId} />}
      </Panel>

      <Panel title={t("pilot.modelsTitle")}>
        <DataTable caption={t("pilot.modelsTitle")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colModel")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colRole")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colLicence")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colPin")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colNote")}
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.models.map((model) => (
              <tr key={model.name} className="border-rule border-b align-top">
                <th scope="row" className={`${ROW_TH_CLASS} font-mono text-xs`}>
                  <span className="block">{model.name}</span>
                  {model.size_mb !== null && (
                    <span className="block font-normal font-sans text-ink-2">
                      {t("pilot.sizeMb", { val: formatCount(model.size_mb, lng) })}
                    </span>
                  )}
                </th>
                <td className={TD_CLASS}>{model.role}</td>
                <td className={`${TD_CLASS} whitespace-nowrap`}>{model.licence}</td>
                <td className={TD_CLASS}>
                  <div className="flex flex-col items-start gap-1">
                    <Chip
                      wrap
                      look={
                        model.pin_state === "pinned"
                          ? { icon: LockIcon, className: "text-go bg-go-wash border-go" }
                          : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid border-dashed" }
                      }
                    >
                      {t(`pilot.pinState.${model.pin_state}`)}
                    </Chip>
                    {model.sha256_prefix && (
                      <span className="font-mono text-ink-2 text-xs">sha256:{model.sha256_prefix}…</span>
                    )}
                  </div>
                </td>
                <td className={`${TD_CLASS} max-w-[var(--prose-measure)] text-xs`}>{model.status_note}</td>
              </tr>
            ))}
          </tbody>
        </DataTable>
      </Panel>
    </div>
  );
}

function formatCalibration(run: PilotMetrics["benchmark_runs"][number], lng: Language, naLabel: string): string {
  if (run.brier_bp === null && run.ece_bp === null && run.macro_f1_bp === null) return naLabel;
  const brier = run.brier_bp === null ? "—" : formatFixed(run.brier_bp / 10_000, 3, lng);
  const ece = run.ece_bp === null ? "—" : formatFixed(run.ece_bp / 10_000, 3, lng);
  const f1 = run.macro_f1_bp === null ? "—" : formatPercent(run.macro_f1_bp, lng);
  return `${brier} / ${ece} / ${f1}`;
}

function BenchmarkRunRow({ run, lng }: { run: PilotMetrics["benchmark_runs"][number]; lng: Language }) {
  const { t } = useTranslation();
  const na = t("pilot.notApplicable");
  const isPilot = run.dataset_kind === "pilot";
  const decoys =
    run.decoy_total > 0 ? `${formatCount(run.decoy_passed, lng)}/${formatCount(run.decoy_total, lng)}` : na;
  const speed =
    run.median_tok_s_hundredths !== null
      ? t("pilot.tokPerSec", { val: formatHundredths(run.median_tok_s_hundredths, lng) })
      : na;
  const rss = run.peak_rss_mib !== null ? t("pilot.mib", { val: formatCount(run.peak_rss_mib, lng) }) : na;

  return (
    <tr className="border-rule border-b align-top">
      <th scope="row" className={ROW_TH_CLASS}>
        <span className="block">{run.fixture_id}</span>
        <span className="block font-normal text-ink-2 text-xs">{formatPlainDate(run.measured_on, lng)}</span>
      </th>
      <td className={TD_CLASS}>
        <Chip
          wrap
          look={
            isPilot
              ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
              : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
          }
        >
          {isPilot ? t("pilot.datasetRowPilot") : t("pilot.datasetRowSynthetic")}
        </Chip>
      </td>
      <td className={TD_CLASS}>{run.mode}</td>
      <td className={`${TD_CLASS} text-right font-semibold ${run.confident_wrong_met === 0 ? "text-go" : "text-nogo"}`}>
        <span className="inline-flex items-center justify-end gap-1">
          {run.confident_wrong_met === 0 ? <GoIcon /> : <BlockedIcon />}
          {formatCount(run.confident_wrong_met, lng)}
        </span>
      </td>
      <td className={`${TD_CLASS} text-right`}>{decoys}</td>
      <td className={`${TD_CLASS} text-right font-mono text-xs`}>{formatCalibration(run, lng, na)}</td>
      <td className={`${TD_CLASS} text-right`}>{speed}</td>
      <td className={`${TD_CLASS} text-right`}>{rss}</td>
    </tr>
  );
}
