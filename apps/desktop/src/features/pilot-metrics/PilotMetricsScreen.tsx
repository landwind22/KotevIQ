import { useSuspenseQuery } from "@tanstack/react-query";
import { useId } from "react";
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
import { AlertIcon, GoIcon, LockIcon, NoGoIcon } from "../../shared/ui/icons";

function UsefulForgottenSection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <h2 id={headingId} className="font-semibold text-lg">
        {t("pilot.usefulTitle")}
      </h2>
      <p className="mt-1 mb-2 max-w-prose text-ink-2 text-sm">{t("pilot.usefulSubtitle")}</p>
      <p className="mb-3 flex flex-wrap items-center gap-4 text-ink-2 text-xs">
        <span className="inline-flex items-center gap-1.5">
          <span aria-hidden="true" className="inline-block h-2.5 w-4 border border-rule-strong bg-go" />
          {t("pilot.legendForgotten")}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span aria-hidden="true" className="inline-block h-2.5 w-4 border border-rule-strong bg-ink" />
          {t("pilot.legendKnown")}
        </span>
      </p>
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-left text-sm">
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className="py-2 pr-3 font-medium">
                {t("pilot.colDept")}
              </th>
              <th scope="col" className="py-2 pr-3 text-right font-medium">
                {t("pilot.colForgotten")}
              </th>
              <th scope="col" className="py-2 pr-3 text-right font-medium">
                {t("pilot.colKnown")}
              </th>
              <th scope="col" className="py-2 pr-3 text-right font-medium">
                {t("pilot.colNotUseful")}
              </th>
              <th scope="col" className="w-48 py-2 font-medium">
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
                <tr key={row.department} className="border-rule border-b">
                  <th scope="row" className="py-2 pr-3 font-semibold">
                    {t(`department.${row.department}`)}
                  </th>
                  <td className="py-2 pr-3 text-right font-semibold text-go">
                    {formatCount(row.useful_forgotten, lng)}
                  </td>
                  <td className="py-2 pr-3 text-right">{formatCount(row.useful_known, lng)}</td>
                  <td className="py-2 pr-3 text-right text-ink-2">{formatCount(row.not_useful, lng)}</td>
                  <td className="py-2">
                    <div className="flex items-center gap-2">
                      <div aria-hidden="true" className="flex h-2.5 flex-1 border border-rule-strong bg-paper">
                        <div className="h-full bg-go" style={{ width: `${forgottenPct}%` }} />
                        <div className="h-full bg-ink" style={{ width: `${knownPct}%` }} />
                      </div>
                      <span className="w-10 text-right font-semibold text-xs">{formatPercent(usefulBp, lng)}</span>
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function EvaluatorAgreementSection({ metrics, lng }: { metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="border border-rule-strong bg-sheet p-4">
      <h2 id={headingId} className="mb-3 font-semibold text-lg">
        {t("pilot.agreementTitle")}
      </h2>
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-left text-sm">
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className="py-2 pr-3 font-medium">
                {t("pilot.colTender")}
              </th>
              <th scope="col" className="py-2 pr-3 font-medium">
                {t("pilot.colRail")}
              </th>
              <th scope="col" className="py-2 pr-3 font-medium">
                {t("pilot.colBlind")}
              </th>
              <th scope="col" className="py-2 pr-3 text-right font-medium">
                {t("pilot.colDelta")}
              </th>
              <th scope="col" className="py-2 font-medium">
                {t("pilot.colGatesMatch")}
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.evaluator_agreement.map((row) => (
              <tr key={row.tender_label} className="border-rule border-b align-middle">
                <th scope="row" className="py-2 pr-3 font-medium">
                  {row.tender_label}
                </th>
                <td className="py-2 pr-3">
                  <span className="mr-2 font-semibold">{formatPercent(row.rail_basis_points, lng)}</span>
                  <VerdictChip score={{ basis_points: row.rail_basis_points, band: row.rail_band }} blocked={false} />
                </td>
                <td className="py-2 pr-3">
                  <span className="mr-2 font-semibold">{formatPercent(row.blind_evaluator_basis_points, lng)}</span>
                  <VerdictChip
                    score={{ basis_points: row.blind_evaluator_basis_points, band: row.blind_evaluator_band }}
                    blocked={false}
                  />
                </td>
                <td className="py-2 pr-3 text-right font-mono text-xs">{formatSignedDeltaBp(row.delta_bp, lng)}</td>
                <td className="py-2">
                  <Chip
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
        </table>
      </div>
    </section>
  );
}

/** Honest pilot telemetry: synthetic disclosure, FR-105 ratings, FR-100 agreement, CPU ledger, AIBOM. */
export function PilotMetricsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const benchId = useId();
  const modelsId = useId();

  const { data: metrics } = useSuspenseQuery({
    queryKey: ["pilot-metrics", tenderId],
    queryFn: () => api.pilotMetrics({ tenderId }),
  });

  return (
    <div className="flex flex-col gap-5">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="font-semibold text-2xl leading-tight">{t("pilot.title")}</h1>
        <Chip
          look={
            metrics.dataset_kind === "synthetic"
              ? { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
              : { icon: GoIcon, className: "text-go bg-go-wash border-go" }
          }
        >
          {metrics.dataset_kind === "synthetic" ? t("pilot.syntheticBadge") : t("pilot.pilotBadge")}
        </Chip>
      </header>

      <p className="border border-mid bg-mid-wash px-4 py-3 text-ink text-sm">{metrics.dataset_note}</p>

      {metrics.useful_forgotten.length > 0 && <UsefulForgottenSection metrics={metrics} lng={lng} />}
      {metrics.evaluator_agreement.length > 0 && <EvaluatorAgreementSection metrics={metrics} lng={lng} />}

      <section aria-labelledby={benchId} className="border border-rule-strong bg-sheet p-4">
        <h2 id={benchId} className="mb-3 font-semibold text-lg">
          {t("pilot.benchTitle")}
        </h2>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colFixture")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colMode")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("pilot.colWrongMet")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("pilot.colDecoys")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("pilot.colSpeed")}
                </th>
                <th scope="col" className="py-2 text-right font-medium">
                  {t("pilot.colRss")}
                </th>
              </tr>
            </thead>
            <tbody>
              {metrics.benchmark_runs.map((run) => (
                <tr key={run.fixture_id} className="border-rule border-b">
                  <th scope="row" className="py-2 pr-3 font-medium">
                    <span className="block">{run.fixture_id}</span>
                    <span className="block font-normal text-ink-2 text-xs">
                      {formatPlainDate(run.measured_on, lng)}
                    </span>
                  </th>
                  <td className="py-2 pr-3">{run.mode}</td>
                  <td
                    className={`py-2 pr-3 text-right font-semibold ${run.confident_wrong_met === 0 ? "text-go" : "text-nogo"}`}
                  >
                    {formatCount(run.confident_wrong_met, lng)}
                  </td>
                  <td className="py-2 pr-3 text-right">
                    {run.decoy_total > 0
                      ? `${formatCount(run.decoy_passed, lng)}/${formatCount(run.decoy_total, lng)}`
                      : t("pilot.notApplicable")}
                  </td>
                  <td className="py-2 pr-3 text-right">
                    {run.median_tok_s_hundredths !== null
                      ? t("pilot.tokPerSec", { val: formatHundredths(run.median_tok_s_hundredths, lng) })
                      : t("pilot.notApplicable")}
                  </td>
                  <td className="py-2 text-right">
                    {run.peak_rss_mib !== null
                      ? t("pilot.mib", { val: formatCount(run.peak_rss_mib, lng) })
                      : t("pilot.notApplicable")}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section aria-labelledby={modelsId} className="border border-rule-strong bg-sheet p-4">
        <h2 id={modelsId} className="mb-3 font-semibold text-lg">
          {t("pilot.modelsTitle")}
        </h2>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colModel")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colRole")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colLicence")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("pilot.colPin")}
                </th>
                <th scope="col" className="py-2 font-medium">
                  {t("pilot.colNote")}
                </th>
              </tr>
            </thead>
            <tbody>
              {metrics.models.map((model) => (
                <tr key={model.name} className="border-rule border-b align-top">
                  <th scope="row" className="py-2 pr-3 font-mono font-semibold text-xs">
                    <span className="block">{model.name}</span>
                    {model.size_mb !== null && (
                      <span className="block font-normal font-sans text-ink-2">
                        {t("pilot.sizeMb", { val: formatCount(model.size_mb, lng) })}
                      </span>
                    )}
                  </th>
                  <td className="py-2 pr-3">{model.role}</td>
                  <td className="py-2 pr-3 whitespace-nowrap">{model.licence}</td>
                  <td className="py-2 pr-3">
                    <div className="flex flex-col items-start gap-1">
                      <Chip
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
                  <td className="py-2 text-xs">{model.status_note}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
}
