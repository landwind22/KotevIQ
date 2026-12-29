import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { binds, countingOf, decidingScore, isGate } from "../../bindings/gates";
import {
  type AuthorityDesk,
  type Counting,
  type ItemCounts,
  PREFERRED_BP,
  type ReqId,
  type Requirement,
  type TenderId,
} from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { pointsOf, useCountingText } from "../../shared/counting";
import { asLanguage, formatCount, formatInstant, formatPercent, formatWeight } from "../../shared/i18n/format";
import { asOneLine } from "../../shared/one-line";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput, TextArea } from "../../shared/ui/field";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { RequirementSelect } from "./RequirementSelect";

const IMPORTANCE = ["normal", "important", "critical"] as const satisfies readonly Counting["importance"][];
const COUNTS = [
  "answered",
  "partly_answered",
  "unanswered",
  "with_document",
  "document_missing",
  "not_applicable",
] as const satisfies readonly (keyof ItemCounts)[];

/** Each answer with and without its document, and the share of the weight that it brings (ADR-0082). */
const SHARES = [
  ["met", "shown", "full"],
  ["met", "missing", "half"],
  ["partly_met", "shown", "half"],
  ["partly_met", "missing", "quarter"],
  ["none", "either", "zero"],
] as const;

function HowItCounts({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { at_least_bp } = desk.readiness.rule;
  return (
    <Disclosure title={t("readiness.counting.how.open")}>
      <p className="max-w-[var(--prose-measure)] text-sm">{t("readiness.counting.how.body")}</p>
      <DataTable caption={t("readiness.counting.how.open")}>
        <thead className="border-rule-strong border-b text-ink-2">
          <tr>
            {(["answer", "document", "share"] as const).map((column) => (
              <th key={column} scope="col" className={TH_CLASS}>
                {t(`readiness.counting.how.column.${column}`)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {SHARES.map(([answer, document, score]) => (
            <tr key={`${answer}-${document}`} className="border-rule border-b align-top">
              <th scope="row" className={ROW_TH_CLASS}>
                {t(`readiness.counting.how.answer.${answer}`)}
              </th>
              <td className={TD_CLASS}>{t(`readiness.counting.how.document.${document}`)}</td>
              <td className={TD_CLASS}>{t(`score.${score}`)}</td>
            </tr>
          ))}
        </tbody>
      </DataTable>
      <p className="max-w-[var(--prose-measure)] text-sm">
        {t("readiness.counting.how.release", { least: formatPercent(at_least_bp, lng) })}{" "}
        {at_least_bp < PREFERRED_BP &&
          t("readiness.counting.how.grades", { preferred: formatPercent(PREFERRED_BP, lng) })}
      </p>
    </Disclosure>
  );
}

function RuleForm({ tenderId, requirements }: { tenderId: TenderId; requirements: Requirement[] }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { role } = useSession();
  const [reqId, setReqId] = useState<ReqId | null>(null);
  /** What the person changed for which requirement. The rest stands as it counts now. */
  const [edited, setEdited] = useState<{ of: ReqId | null; to: Partial<Counting> }>({ of: null, to: {} });
  const [reason, setReason] = useState("");
  const chosen = requirements.find((r) => r.req_id === reqId);
  const counting = chosen && { ...countingOf(chosen), ...(edited.of === reqId ? edited.to : {}) };
  const edit = (to: Partial<Counting>) =>
    setEdited((now) => ({ of: reqId, to: now.of === reqId ? { ...now.to, ...to } : to }));
  // Without its document, or left out, a gate could lose the bid.
  const isLocked = chosen !== undefined && isGate(chosen) && role !== "authority";
  const save = useMutation({
    mutationFn: (sent: { requirement: Requirement; counting: Counting; reason: string }) =>
      api.ruleOnCounting({
        tenderId,
        reqId: sent.requirement.req_id,
        counting: sent.counting,
        reason: asOneLine(sent.reason),
      }),
    onSuccess: async (updated, sent) => {
      await showReply(queryClient, ["desk", tenderId], updated);
      // What the person chose or typed while the answer was on its way stays.
      setReqId((now) => (now === sent.requirement.req_id ? null : now));
      setReason((now) => (now === sent.reason ? "" : now));
      setEdited((now) => (now.of === sent.requirement.req_id ? { of: null, to: {} } : now));
      for (const queryKey of [
        ["readiness-detail", tenderId],
        ["final-polish", tenderId],
        ["change-trace", tenderId],
        ["my-section"],
      ]) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });
  const yesOrNo = (name: "needs_document" | "applies") => (
    <Field
      label={t(`readiness.counting.form.${name}.label`)}
      hint={t(isLocked ? "readiness.counting.form.gate" : `readiness.counting.form.${name}.hint`)}
    >
      <SelectInput
        disabled={isLocked}
        value={String(counting?.[name] ?? true)}
        onChange={(event) => edit({ [name]: event.target.value === "true" })}
      >
        <option value="true">{t(`readiness.counting.form.${name}.yes`)}</option>
        <option value="false">{t(`readiness.counting.form.${name}.no`)}</option>
      </SelectInput>
    </Field>
  );
  return (
    <Disclosure title={t("readiness.counting.form.open")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("readiness.counting.form.body")}</p>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          if (chosen && counting && !save.isPending) save.mutate({ requirement: chosen, counting, reason });
        }}
      >
        <RequirementSelect
          requirements={requirements}
          chosen={chosen}
          onChoose={setReqId}
          hint={t(`readiness.counting.form.which.${role === "authority" ? "authority" : "bid_manager"}`)}
        />
        {counting && (
          <>
            <Field label={t("readiness.counting.form.importance.label")}>
              <SelectInput
                value={counting.importance}
                onChange={(event) => edit({ importance: event.target.value as Counting["importance"] })}
              >
                {IMPORTANCE.map((importance) => (
                  <option key={importance} value={importance}>
                    {t(`readiness.counting.form.importance.${importance}`)}
                  </option>
                ))}
              </SelectInput>
            </Field>
            {yesOrNo("needs_document")}
            {yesOrNo("applies")}
          </>
        )}
        <Field label={t("readiness.gates.reason")}>
          <TextArea
            rows={2}
            required
            maxLength={200}
            value={reason}
            onChange={(event) => setReason(event.target.value)}
          />
        </Field>
        <Button type="submit" disabled={save.isPending}>
          {t("readiness.counting.form.save")}
        </Button>
      </form>
      <StatusRegion
        tone="go"
        message={
          save.isSuccess
            ? t("readiness.counting.form.done", { clause: save.variables.requirement.clause_ref ?? "?" })
            : null
        }
      />
      <InlineAlert message={save.isError ? t("readiness.gates.failed") : null} />
    </Disclosure>
  );
}

function ChangedRow({ requirement, desk }: { requirement: Requirement; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  const inWords = useCountingText();
  const { counting_ruling: ruling } = requirement;
  if (ruling === null) return null;
  return (
    <tr className="border-rule border-b align-top">
      <th scope="row" className={ROW_TH_CLASS}>
        <SourceClauseButton
          docId={requirement.doc_id}
          page={requirement.page}
          label={t("sourceViewer.openShort", {
            clause: requirement.clause_ref ?? "?",
            page: formatCount(requirement.page, lng),
          })}
        />
        <p className="mt-1 max-w-[var(--prose-measure)] font-normal">{requirement.quote}</p>
      </th>
      <td className={TD_CLASS}>
        {inWords(countingOf(requirement))}
        {ruling.importance_only && <p className="text-ink-2 text-xs">{t("counting.importanceOnly")}</p>}
      </td>
      <td className={TD_CLASS}>
        {t("readiness.counting.byHand", {
          person: desk.key_holders.find((k) => k.key_id === ruling.ruled_by)?.person ?? t("bucket.unknownOwner"),
          at: formatInstant(ruling.ruled_at, session.time_zone, lng),
          reason: ruling.reason,
        })}
      </td>
    </tr>
  );
}

/** The Authority has spoken on it, so nobody else changes how it counts (C-10). */
const isSettled = (req: Requirement) => req.counting_ruling?.by_authority === true || req.override_reason !== null;

/** The sums behind the score of the bid, and what somebody changed in how a requirement counts (FR-42, ADR-0082). */
export function CountingPanel({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { role } = useSession();
  const { readiness } = desk;
  const { of, basisPoints } = decidingScore(
    readiness.rule,
    readiness.score?.basis_points ?? null,
    readiness.others_basis_points,
  );
  const lines = readiness.sections.flatMap((s) => s.lines).filter((line) => of === "overall" || !line.is_gate);
  const { earned, possible } = pointsOf(lines);
  const live = desk.requirements.filter((r) => r.superseded === null && binds(r));
  const list = useFirstRows(live.filter((r) => r.counting_ruling !== null));
  const { status } = desk.tender;
  const canChange = status === "draft" || status === "open" || status === "with_authority";
  return (
    <Panel title={t("readiness.counting.title")}>
      <p className="max-w-[var(--prose-measure)] text-sm">
        {basisPoints === null
          ? t("readiness.counting.sum.none")
          : t(`readiness.counting.sum.${of}`, {
              earned: formatWeight(earned, lng),
              possible: formatWeight(possible, lng),
              score: formatPercent(basisPoints, lng),
            })}
      </p>
      <dl className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
        {COUNTS.map((name) => (
          <div key={name} className="border border-rule bg-paper px-3 py-2 text-xs">
            <dt className="text-ink-2">{t(`readiness.counting.count.${name}`)}</dt>
            <dd className="font-semibold text-sm">{formatCount(readiness.counts[name], lng)}</dd>
          </div>
        ))}
      </dl>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("readiness.counting.countsNote")}</p>
      <HowItCounts desk={desk} />
      {list.rows.length > 0 && (
        <DataTable caption={t("readiness.counting.changed")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              {(["clause", "how", "why"] as const).map((column) => (
                <th key={column} scope="col" className={TH_CLASS}>
                  {t(`readiness.counting.column.${column}`)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {list.rows.map((requirement) => (
              <ChangedRow key={requirement.req_id} requirement={requirement} desk={desk} />
            ))}
          </tbody>
        </DataTable>
      )}
      <MoreRows list={list} />
      {canChange && (
        <div className="print:hidden">
          <RuleForm tenderId={tenderId} requirements={live.filter((r) => role === "authority" || !isSettled(r))} />
        </div>
      )}
    </Panel>
  );
}
