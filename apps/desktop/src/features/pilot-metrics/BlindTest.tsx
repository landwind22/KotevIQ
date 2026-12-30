import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { BlindSheet, Evaluator, PilotMetrics, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount, formatPercent, formatPoints, type Language } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { Field, SelectInput, TextInput } from "../../shared/ui/field";
import { AlertIcon, GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";

const DEFAULT_GAP_POINTS = "10";
/** A sheet that nobody filled in lacks every line. These are enough to find the place. */
const MOST_LINES = 15;

/** Two people score the released bid as the leads wrote it and as it went out, and do not know which is which. */
export function BlindTest({ tenderId, metrics, lng }: { tenderId: TenderId; metrics: PilotMetrics; lng: Language }) {
  const { t } = useTranslation();
  const { state, has_packs } = metrics.blind_test;
  return (
    <Panel title={t("pilot.blind.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("pilot.blind.what")}</p>
      {state === "ready" ? (
        <SavePack tenderId={tenderId} test={metrics.blind_test} lng={lng} />
      ) : (
        <p className="max-w-[var(--prose-measure)] text-sm">{t(`pilot.blind.state.${state}`)}</p>
      )}
      {has_packs && <ReadSheet tenderId={tenderId} />}
      {metrics.blind_scores.length > 0 && <Scores scores={metrics.blind_scores} lng={lng} />}
    </Panel>
  );
}

function SavePack({ tenderId, test, lng }: { tenderId: TenderId; test: PilotMetrics["blind_test"]; lng: Language }) {
  const { t, i18n } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [evaluator, setEvaluator] = useState<Evaluator>(1);
  const [language, setLanguage] = useState<Language>(asLanguage(i18n.language));
  const [gap, setGap] = useState(DEFAULT_GAP_POINTS);
  const agreedGap = test.agreed_gap_bp;
  const save = useMutation({
    mutationFn: () =>
      api.saveBlindPack({ tenderId, evaluator, language, agreedGapBp: agreedGap ?? Math.round(Number(gap) * 100) }),
    // Also after a failure: the core knows whether the first pack fixed the difference.
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["pilot-metrics", tenderId] }),
  });
  return (
    <form
      className="flex flex-col items-start gap-3 border-rule border-t pt-3"
      aria-label={t("pilot.blind.savePack")}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <h3 className="font-semibold text-sm">{t("pilot.blind.savePack")}</h3>
      <div className="flex flex-wrap items-end gap-3">
        <Field label={t("pilot.blind.evaluator")}>
          <SelectInput value={evaluator} onChange={(event) => setEvaluator(event.target.value === "2" ? 2 : 1)}>
            {([1, 2] as const).map((n) => (
              <option key={n} value={n}>
                {t(test.scored.includes(n) ? "pilot.blind.evaluatorScored" : "pilot.blind.evaluatorNo", { n })}
              </option>
            ))}
          </SelectInput>
        </Field>
        <Field label={t("pilot.blind.language")}>
          <SelectInput value={language} onChange={(event) => setLanguage(asLanguage(event.target.value))}>
            <option value="en">English</option>
            <option value="fr">Français</option>
          </SelectInput>
        </Field>
      </div>
      {agreedGap === null ? (
        <Field label={t("pilot.blind.gap")} hint={t("pilot.blind.gapHint")}>
          <TextInput
            type="number"
            required
            min={1}
            max={100}
            step={1}
            className="w-24"
            value={gap}
            onChange={(event) => setGap(event.target.value)}
          />
        </Field>
      ) : (
        <p className="max-w-[var(--prose-measure)] text-sm">
          {t("pilot.blind.gapFixed", { gap: formatPoints(agreedGap, lng) })}
        </p>
      )}
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("pilot.blind.plain")}</p>
      <Button type="submit" disabled={save.isPending}>
        {t("pilot.blind.save")}
      </Button>
      <StatusRegion tone="go" message={save.data ? t("pilot.blind.saved", { file: save.data.file_name }) : null} />
      <InlineAlert message={save.isError ? t("pilot.blind.saveFailed") : null} />
    </form>
  );
}

function ReadSheet({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const read = useMutation({
    mutationFn: () => api.readBlindSheet({ tenderId }),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["pilot-metrics", tenderId] }),
  });
  const refused = (sheet: BlindSheet | null | undefined) => {
    if (sheet?.outcome === "not_ours") return t("pilot.blind.notOurs");
    if (sheet?.outcome !== "unfinished") return null;
    const rows = sheet.rows.slice(0, MOST_LINES).join(", ");
    return t("pilot.blind.unfinished", { rows: sheet.rows.length > MOST_LINES ? `${rows}, …` : rows });
  };
  return (
    <div className="flex flex-col items-start gap-3 border-rule border-t pt-3">
      <h3 className="font-semibold text-sm">{t("pilot.blind.readSheet")}</h3>
      <Button onClick={() => read.mutate()} disabled={read.isPending}>
        {t("pilot.blind.read")}
      </Button>
      <StatusRegion
        tone="go"
        message={read.data?.outcome === "recorded" ? t("pilot.blind.recorded", { n: read.data.evaluator }) : null}
      />
      <InlineAlert message={read.isError ? t("pilot.blind.readFailed") : refused(read.data)} />
    </div>
  );
}

function Scores({ scores, lng }: { scores: PilotMetrics["blind_scores"]; lng: Language }) {
  const { t } = useTranslation();
  const number = `${TH_CLASS} text-right`;
  return (
    <DataTable caption={t("pilot.blind.scores")}>
      <thead className="border-rule-strong border-b text-ink-2">
        <tr>
          <th scope="col" className={TH_CLASS}>
            {t("pilot.blind.colTender")}
          </th>
          <th scope="col" className={number}>
            {t("pilot.blind.colBefore")}
          </th>
          <th scope="col" className={number}>
            {t("pilot.blind.colAfter")}
          </th>
          <th scope="col" className={number}>
            {t("pilot.colRail")}
          </th>
          <th scope="col" className={TH_CLASS}>
            {t("pilot.blind.colGap")}
          </th>
          <th scope="col" className={number}>
            {t("pilot.blind.colUnanswered")}
          </th>
        </tr>
      </thead>
      <tbody>
        {scores.map((score) => (
          <tr key={`${score.tender_id}-${score.round}-${score.evaluator}`} className="border-rule border-b align-top">
            <th scope="row" className={ROW_TH_CLASS}>
              {score.title}
              <span className="block font-normal text-ink-2 text-xs">
                {t("pilot.blind.roundAndEvaluator", { round: score.round, n: score.evaluator })}
              </span>
            </th>
            <td className={`${TD_CLASS} text-right`}>{formatPercent(score.original_bp, lng)}</td>
            <td className={`${TD_CLASS} text-right font-semibold`}>{formatPercent(score.polished_bp, lng)}</td>
            <td className={`${TD_CLASS} text-right`}>{formatPercent(score.rail_bp, lng)}</td>
            <td className={TD_CLASS}>
              <Chip
                wrap
                look={
                  score.is_within_gap
                    ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                    : { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
                }
              >
                {t(score.is_within_gap ? "pilot.blind.within" : "pilot.blind.beyond", {
                  gap: formatPoints(Math.abs(score.rail_bp - score.polished_bp), lng),
                  agreed: formatPoints(score.agreed_gap_bp, lng),
                })}
              </Chip>
            </td>
            <td className={`${TD_CLASS} text-right ${score.no_answer_found > 0 ? "font-semibold text-nogo" : ""}`}>
              {formatCount(score.no_answer_found, lng)}
            </td>
          </tr>
        ))}
      </tbody>
    </DataTable>
  );
}
