import { useSuspenseQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { PilotMetrics, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import {
  asLanguage,
  formatCount,
  formatHundredths,
  formatPercent,
  formatPlainDate,
  formatSignedDeltaBp,
  type Language,
} from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Chip } from "../../shared/ui/chip";
import { AlertIcon, BlockedIcon, GoIcon, LockIcon, NoGoIcon } from "../../shared/ui/icons";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";

function UsefulForgottenSection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  return (
    <Panel title={t("pilot.usefulTitle")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("pilot.usefulSubtitle")}</p>
      <p className="flex flex-wrap items-center gap-4 text-ink-2 text-xs">
        <span className="inline-flex items-center gap-1.5">
          <span aria-hidden="true" className="inline-block h-2.5 w-4 border border-rule-strong bg-go" />
          {t("pilot.legendForgotten")}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span aria-hidden="true" className="inline-block h-2.5 w-4 border border-rule-strong bg-ink" />
          {t("pilot.legendKnown")}
        </span>
      </p>
      <DataTable>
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
            <th scope="col" className={`${TH_CLASS} w-48`}>
              {t("pilot.colShare")}
            </th>
          </tr>
        </thead>
        <tbody>
          {metrics.useful_forgotten.map((row) => {
            const total = Math.max(1, row.total_rated);
            const forgottenPct = Math.round((row.useful_forgotten / total) * 100);
            const knownPct = Math.min(Math.round((row.useful_known / total) * 100), Math.max(0, 100 - forgottenPct));
            const usefulBp = Math.floor(((row.useful_forgotten + row.useful_known) * 10_000) / total);
            return (
              <tr key={row.department} className="border-rule border-b align-top">
                <th scope="row" className={ROW_TH_CLASS}>
                  {t(`department.${row.department}`)}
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
                  <div className="flex items-center gap-2">
                    <div aria-hidden="true" className="flex h-2.5 flex-1 border border-rule-strong bg-paper">
                      <div className="h-full bg-go" style={{ width: `${forgottenPct}%` }} />
                      <div className="h-full bg-ink" style={{ width: `${knownPct}%` }} />
                    </div>
                    <span className="min-w-14 text-right font-semibold text-xs">{formatPercent(usefulBp, lng)}</span>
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

function EvaluatorAgreementSection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  return (
    <Panel title={t("pilot.agreementTitle")}>
      <DataTable>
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
    </Panel>
  );
}

/** Honest pilot telemetry: synthetic disclosure, FR-105 ratings, FR-100 agreement, CPU ledger, AIBOM. */
export function PilotMetricsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();

  const { data: metrics } = useSuspenseQuery({
    queryKey: ["pilot-metrics", tenderId],
    queryFn: () => api.pilotMetrics({ tenderId }),
  });

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-center justify-between gap-3">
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
      </header>

      <div className="border border-mid bg-mid-wash px-4 py-3 text-ink text-sm">
        <p className="max-w-[var(--prose-measure)]">{metrics.dataset_note}</p>
      </div>

      {metrics.useful_forgotten.length > 0 && <UsefulForgottenSection metrics={metrics} lng={lng} />}
      {metrics.evaluator_agreement.length > 0 && <EvaluatorAgreementSection metrics={metrics} lng={lng} />}

      <Panel title={t("pilot.benchTitle")}>
        <DataTable>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("pilot.colFixture")}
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
                {t("pilot.colSpeed")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("pilot.colRss")}
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.benchmark_runs.map((run) => (
              <tr key={run.fixture_id} className="border-rule border-b align-top">
                <th scope="row" className={ROW_TH_CLASS}>
                  <span className="block">{run.fixture_id}</span>
                  <span className="block font-normal text-ink-2 text-xs">{formatPlainDate(run.measured_on, lng)}</span>
                </th>
                <td className={TD_CLASS}>{run.mode}</td>
                <td
                  className={`${TD_CLASS} text-right font-semibold ${
                    run.confident_wrong_met === 0 ? "text-go" : "text-nogo"
                  }`}
                >
                  <span className="inline-flex items-center justify-end gap-1">
                    {run.confident_wrong_met === 0 ? <GoIcon /> : <BlockedIcon />}
                    {formatCount(run.confident_wrong_met, lng)}
                  </span>
                </td>
                <td className={`${TD_CLASS} text-right`}>
                  {run.decoy_total > 0
                    ? `${formatCount(run.decoy_passed, lng)}/${formatCount(run.decoy_total, lng)}`
                    : t("pilot.notApplicable")}
                </td>
                <td className={`${TD_CLASS} text-right`}>
                  {run.median_tok_s_hundredths !== null
                    ? t("pilot.tokPerSec", { val: formatHundredths(run.median_tok_s_hundredths, lng) })
                    : t("pilot.notApplicable")}
                </td>
                <td className={`${TD_CLASS} text-right`}>
                  {run.peak_rss_mib !== null
                    ? t("pilot.mib", { val: formatCount(run.peak_rss_mib, lng) })
                    : t("pilot.notApplicable")}
                </td>
              </tr>
            ))}
          </tbody>
        </DataTable>
      </Panel>

      <Panel title={t("pilot.modelsTitle")}>
        <DataTable>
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
