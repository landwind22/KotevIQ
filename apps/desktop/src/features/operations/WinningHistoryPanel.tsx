import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { OperationsOverview, TenderId, WinningHistory } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatPercent, type Language } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { type ChosenReason, LossReasonField } from "./LossReasonField";

type Pattern = WinningHistory["patterns"][number];
type Archived = OperationsOverview["success_log"][number];

const EMPTY = {
  corrects: null as TenderId | null,
  title: "",
  outcome: "won" as "won" | "lost",
  buyer: "",
  value: "",
  reason: "" as ChosenReason,
  debrief: "",
};

const asTyped = (entry: Archived): typeof EMPTY => ({
  corrects: entry.tender_id,
  title: entry.title,
  outcome: entry.outcome === "won" ? "won" : "lost",
  buyer: entry.buyer ?? "",
  value: entry.contract_value_band ?? "",
  reason: (entry.loss_reason_code ?? "") as ChosenReason,
  debrief: entry.debrief,
});

/** A bid from before the app was in use, so that the comparison does not have to start from nothing. */
function PastTenderForm({ archive }: { archive: readonly Archived[] }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [typed, setTyped] = useState(EMPTY);
  const [hasCorrected, setHasCorrected] = useState(false);
  const change = (part: Partial<typeof EMPTY>) => setTyped((before) => ({ ...before, ...part }));
  const entered = archive.filter((entry) => entry.pack_loaded_at === null);
  const add = useMutation({
    mutationFn: (sent: typeof EMPTY) =>
      api.addPastTender({
        corrects: sent.corrects,
        title: sent.title.trim(),
        outcome: sent.outcome,
        buyer: sent.buyer.trim() || null,
        contractValueBand: sent.value.trim() || null,
        lostBecause: sent.outcome === "lost" ? sent.reason || null : null,
        debrief: sent.debrief.trim(),
      }),
    onSuccess: async (_reply, sent) => {
      setHasCorrected(sent.corrects !== null);
      // What the person typed while the answer was on its way stays.
      setTyped((now) => (now === sent ? EMPTY : now));
      await Promise.all(
        ["winning-history", "operations"].map((key) => queryClient.invalidateQueries({ queryKey: [key] })),
      );
    },
  });
  const isTaken = add.error instanceof CoreRefusal && add.error.code === "conflict";
  const failure = typed.corrects === null ? "learning.past.failed" : "learning.past.notCorrected";
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (typed.title.trim() !== "" && !add.isPending) add.mutate(typed);
      }}
    >
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("learning.past.body")}</p>
      {entered.length > 0 && (
        <Field label={t("learning.past.entry")} className="w-full max-w-[var(--prose-measure)]">
          <SelectInput
            value={typed.corrects ?? ""}
            onChange={(event) => {
              const known = entered.find((entry) => entry.tender_id === event.target.value);
              setTyped(known ? asTyped(known) : EMPTY);
            }}
          >
            <option value="">{t("learning.past.entryNew")}</option>
            {entered.map((entry) => (
              <option key={entry.tender_id} value={entry.tender_id}>
                {t("learning.past.entryCorrect", { title: entry.title })}
              </option>
            ))}
          </SelectInput>
        </Field>
      )}
      <div className="grid w-full gap-3 sm:grid-cols-2">
        <Field label={t("learning.past.name")}>
          <TextInput
            type="text"
            required
            maxLength={200}
            value={typed.title}
            onChange={(event) => change({ title: event.target.value })}
          />
        </Field>
        <Field label={t("operations.successLog.colOutcome")}>
          <SelectInput
            value={typed.outcome}
            onChange={(event) => change({ outcome: event.target.value as "won" | "lost" })}
          >
            <option value="won">{t("operations.successLog.outcome.won")}</option>
            <option value="lost">{t("operations.successLog.outcome.lost")}</option>
          </SelectInput>
        </Field>
        <Field label={t("learning.past.buyer")}>
          <TextInput
            type="text"
            maxLength={200}
            value={typed.buyer}
            onChange={(event) => change({ buyer: event.target.value })}
          />
        </Field>
        <Field label={t("operations.successLog.valueBandLabel")}>
          <TextInput
            type="text"
            maxLength={60}
            placeholder="$25M-$50M"
            value={typed.value}
            onChange={(event) => change({ value: event.target.value })}
          />
        </Field>
        {typed.outcome === "lost" && (
          <LossReasonField
            label={t("learning.past.reason")}
            value={typed.reason}
            onChange={(reason) => change({ reason })}
          />
        )}
        <Field label={t("learning.past.debrief")}>
          <TextInput
            type="text"
            maxLength={200}
            value={typed.debrief}
            onChange={(event) => change({ debrief: event.target.value })}
          />
        </Field>
      </div>
      <Button type="submit" disabled={add.isPending}>
        {t(typed.corrects === null ? "learning.past.save" : "learning.past.saveCorrection")}
      </Button>
      <InlineAlert message={add.isError ? t(isTaken ? "learning.past.taken" : failure) : null} />
      <StatusRegion
        tone="go"
        message={add.isSuccess ? t(hasCorrected ? "learning.past.corrected" : "learning.past.saved") : null}
      />
    </form>
  );
}

function Share({ share, lng }: { share: Pattern["with"]; lng: Language }) {
  const { t } = useTranslation();
  return t("learning.history.share", {
    won: formatCount(share.won, lng),
    bids: formatCount(share.bids, lng),
    rate: formatPercent(share.rate_bp, lng),
  });
}

function Patterns({ patterns, lng }: { patterns: readonly Pattern[]; lng: Language }) {
  const { t } = useTranslation();
  const nameOf = (pattern: Pattern) =>
    "name" in pattern
      ? t(`learning.history.factor.${pattern.kind}`, { name: pattern.name })
      : t(`learning.history.factor.${pattern.kind}`);
  return (
    <DataTable caption={t("learning.history.compared")}>
      <thead className="border-rule-strong border-b text-ink-2">
        <tr>
          {(["what", "with", "without", "reading"] as const).map((column) => (
            <th key={column} scope="col" className={TH_CLASS}>
              {t(`learning.history.col.${column}`)}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {patterns.map((pattern) => (
          <tr key={nameOf(pattern)} className="border-rule border-b align-top">
            <th scope="row" className={ROW_TH_CLASS}>
              {nameOf(pattern)}
              {pattern.in_this_bid && (
                <span className="block font-medium text-mid text-xs">{t("learning.history.inThisBid")}</span>
              )}
            </th>
            <td className={TD_CLASS}>
              <Share share={pattern.with} lng={lng} />
            </td>
            <td className={TD_CLASS}>
              <Share share={pattern.without} lng={lng} />
            </td>
            <td className={`${TD_CLASS} ${pattern.clear ? "font-semibold" : "text-ink-2"}`}>
              {t(pattern.clear ? "learning.history.clear" : "learning.history.hint")}
            </td>
          </tr>
        ))}
      </tbody>
    </DataTable>
  );
}

function DebriefWords({ words }: { words: WinningHistory["words"] }) {
  const { t } = useTranslation();
  const isAuthority = useSession().role === "authority";
  // The debriefs stay on the PC of the Authority, so on any other PC there will be no words to wait for.
  if (words === null) return isAuthority && <p className="text-ink-2 text-sm">{t("learning.history.wordsLater")}</p>;
  return (
    <dl className="grid gap-3 text-sm sm:grid-cols-2">
      {(["won", "lost"] as const).map((side) => (
        <div key={side}>
          <dt className="font-semibold">{t(`learning.history.words.${side}`)}</dt>
          <dd>{words[side].join(", ") || t("learning.history.words.none")}</dd>
        </div>
      ))}
    </dl>
  );
}

function History({ history, lng }: { history: WinningHistory; lng: Language }) {
  const { t } = useTranslation();
  const { share, patterns, lost_because } = history;
  return (
    <>
      <p className="max-w-[var(--prose-measure)] text-sm">
        {t("learning.history.count", {
          won: formatCount(history.won, lng),
          decided: formatCount(history.decided, lng),
        })}{" "}
        {share === null
          ? t("learning.history.tooFew")
          : t("learning.history.range", {
              low: formatPercent(share.low_bp, lng),
              high: formatPercent(share.high_bp, lng),
            })}
      </p>
      {patterns.length > 0 && <Patterns patterns={patterns} lng={lng} />}
      {share !== null && patterns.length === 0 && <p className="text-sm">{t("learning.history.nothing")}</p>}
      {lost_because.length > 0 && (
        <div className="flex flex-col gap-1 text-sm">
          <h3 className="font-semibold">{t("learning.history.lostBecause")}</h3>
          <ul className="flex list-disc flex-col gap-1 pl-5">
            {lost_because.map(({ reason, bids }) => (
              <li key={reason}>
                {t("learning.history.reasonCount", {
                  count: bids,
                  n: formatCount(bids, lng),
                  reason: t(`learning.reason.${reason}`),
                })}
              </li>
            ))}
          </ul>
        </div>
      )}
      <DebriefWords words={history.words} />
    </>
  );
}

/** Winning History Intelligence: what the bids that we won and lost have in common (FR-51, FR-109). */
export function WinningHistoryPanel({ tenderId, archive }: { tenderId: TenderId; archive: readonly Archived[] }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const isAuthority = useSession().role === "authority";
  const { data, isError } = useQuery({
    queryKey: ["winning-history", tenderId],
    queryFn: () => api.winningHistory({ tenderId }),
    staleTime: 0,
  });
  return (
    <Panel title={t("learning.history.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("learning.history.body")}</p>
      <InlineAlert message={isError ? t("learning.failed") : null} />
      {data && <History history={data} lng={lng} />}
      {isAuthority && (
        <Disclosure title={t("learning.past.title")}>
          <PastTenderForm archive={archive} />
        </Disclosure>
      )}
    </Panel>
  );
}
