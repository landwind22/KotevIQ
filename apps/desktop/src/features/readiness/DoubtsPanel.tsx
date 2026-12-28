import { useMutation, useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { readAs } from "../../bindings/gates";
import type { AuthorityDesk, Binding, Doubt, Requirement, TenderId, UtcMillis } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { acceptedAtOf, DOUBTS_ID, openDoubts, useDeskUpdate } from "../../shared/doubts";
import { asLanguage, formatCount, formatInstant } from "../../shared/i18n/format";
import { isBeforeSubmission } from "../../shared/missing-items";
import { asOneLine } from "../../shared/one-line";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput, TextArea, TextInput } from "../../shared/ui/field";
import { AlertIcon } from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";

type Outcome = "stands" | "corrected" | "struck";

/** A text is not corrected in place: Final Polish drafts and checks another one. */
const OUTCOMES = {
  reading: [
    ["stands", "doubts.settle.option.reading.stands"],
    ["corrected", "doubts.settle.option.reading.corrected"],
    ["struck", "doubts.settle.option.reading.struck"],
  ],
  text: [
    ["stands", "doubts.settle.option.text.stands"],
    ["struck", "doubts.settle.option.text.struck"],
  ],
} as const;

const BINDINGS = ["gate", "required", "optional"] as const satisfies readonly Binding[];

const aboutOf = (doubt: Doubt) => (acceptedAtOf(doubt) === null ? "reading" : "text");

interface SettleFormProps {
  desk: AuthorityDesk;
  doubt: Doubt;
  requirement: Requirement;
  onSettled: () => void;
}

function SettleForm({ desk, doubt, requirement, onSettled }: SettleFormProps) {
  const { t } = useTranslation();
  const api = useApi();
  const group = useId();
  const tenderId = desk.tender.tender_id;
  const isAuthority = useSession().role === "authority";
  const about = aboutOf(doubt);
  const [outcome, setOutcome] = useState<Outcome | null>(isAuthority ? null : "stands");
  const [quote, setQuote] = useState(requirement.quote);
  const [binding, setBinding] = useState<Binding | "">("");
  const [reason, setReason] = useState("");
  const update = useDeskUpdate(tenderId);
  const settle = useMutation({
    mutationFn: (sent: { outcome: Outcome; quote: string | null; binding: Binding | null; reason: string }) =>
      api.settleDoubt({ tenderId, doubtId: doubt.doubt_id, ...sent }),
    onSuccess: async (updated) => {
      await update(updated);
      onSettled();
    },
  });
  const words = asOneLine(quote);
  const isCorrected = outcome === "corrected";
  const isUnchanged = isCorrected && words === asOneLine(requirement.quote) && binding === readAs(requirement);
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (outcome === null || isUnchanged || settle.isPending || (isCorrected && binding === "")) return;
        const found = isCorrected ? { quote: words, binding: binding || null } : { quote: null, binding: null };
        settle.mutate({ outcome, ...found, reason: asOneLine(reason) });
      }}
    >
      {isAuthority && (
        <fieldset className="flex min-w-0 flex-col">
          <legend className="font-medium text-ink-2 text-xs">{t("doubts.settle.choose")}</legend>
          {OUTCOMES[about].map(([option, label]) => (
            <label key={option} className="flex min-h-[var(--control-min-h)] items-center gap-2 text-sm">
              <input
                type="radio"
                name={group}
                value={option}
                required
                checked={outcome === option}
                onChange={() => setOutcome(option)}
              />
              <span className="max-w-[var(--prose-measure)]">{t(label)}</span>
            </label>
          ))}
        </fieldset>
      )}
      {isCorrected && (
        <>
          <Field
            label={t("doubts.settle.quote")}
            hint={t("doubts.settle.quoteHint")}
            className="w-full max-w-[var(--prose-measure)]"
          >
            <TextArea
              surface="paper"
              rows={3}
              required
              maxLength={4_000}
              value={quote}
              onChange={(event) => setQuote(event.target.value)}
            />
          </Field>
          <Field
            label={t("doubts.binding.label")}
            hint={t("doubts.binding.hint", { binding: t(`doubts.binding.name.${readAs(requirement)}`) })}
            className="w-full max-w-[var(--prose-measure)]"
          >
            <SelectInput
              surface="paper"
              required
              value={binding}
              onChange={(event) => setBinding(event.target.value as Binding | "")}
            >
              <option value="">{t("doubts.chooseKind")}</option>
              {BINDINGS.map((one) => (
                <option key={one} value={one}>
                  {t(`doubts.binding.option.${one}`)}
                </option>
              ))}
            </SelectInput>
          </Field>
        </>
      )}
      {desk.tender.status === "approved" && outcome !== null && outcome !== "stands" && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 text-mid text-sm">
          <AlertIcon />
          {t("doubts.settle.opensAgain")}
        </p>
      )}
      <Field label={t("doubts.settle.reason")} className="w-full max-w-[var(--prose-measure)]">
        <TextInput
          surface="paper"
          type="text"
          required
          maxLength={200}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
        />
      </Field>
      <Button type="submit" disabled={settle.isPending || isUnchanged}>
        {t(isAuthority ? "doubts.settle.save" : "doubts.settle.takeBack")}
      </Button>
      <InlineAlert message={settle.isError ? t("doubts.settle.failed") : null} />
    </form>
  );
}

/** The released text that the doubt is about. The desk does not repeat the texts of the bid, the trace holds them. */
function ReleasedText({ tenderId, doubt, acceptedAt }: { tenderId: TenderId; doubt: Doubt; acceptedAt: UtcMillis }) {
  const { t } = useTranslation();
  const api = useApi();
  const trace = useQuery({ queryKey: ["change-trace", tenderId], queryFn: () => api.changeTrace({ tenderId }) });
  for (const { req_id, at, what } of trace.data?.changes ?? []) {
    if (req_id === doubt.req_id && at === acceptedAt && what.kind === "text_decided") return what.text;
  }
  return t(trace.isPending ? "changeTrace.loading" : "changeTrace.failed");
}

function DoubtEntry({ desk, doubt, children }: { desk: AuthorityDesk; doubt: Doubt; children?: ReactNode }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const zone = useSession().time_zone;
  const requirement = desk.requirements.find((r) => r.req_id === doubt.req_id);
  const personOf = (key: string) =>
    desk.key_holders.find((holder) => holder.key_id === key)?.person ?? t("bucket.unknownOwner");
  if (!requirement) return null;
  const { settled } = doubt;
  const isTakenBack = settled?.outcome.kind === "stands" && settled.settled_by === doubt.raised_by;
  const about = aboutOf(doubt);
  const acceptedAt = acceptedAtOf(doubt);
  return (
    <li className="flex flex-col gap-2 border-rule border-b py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <SourceClauseButton
          docId={requirement.doc_id}
          page={requirement.page}
          label={t("sourceViewer.openShort", {
            clause: requirement.clause_ref ?? "?",
            page: formatCount(requirement.page, lng),
          })}
        />
        <span className="font-semibold text-sm">{t(`doubts.kind.${doubt.kind}`)}</span>
        <span className="text-ink-2 text-xs">{t(`doubts.about.${about}`)}</span>
      </div>
      <blockquote className="max-w-[var(--prose-measure)] whitespace-pre-line break-words border-rule-strong border-l-2 pl-3 text-sm">
        {acceptedAt === null ? (
          requirement.quote
        ) : (
          <ReleasedText tenderId={desk.tender.tender_id} doubt={doubt} acceptedAt={acceptedAt} />
        )}
      </blockquote>
      <p className="max-w-[var(--prose-measure)] break-words text-sm">
        {t("doubts.raised", {
          person: personOf(doubt.raised_by),
          time: formatInstant(doubt.raised_at, zone, lng),
          note: doubt.note,
        })}
      </p>
      {settled && (
        <p className="max-w-[var(--prose-measure)] break-words text-sm">
          {t(`doubts.settled.${isTakenBack ? "takenBack" : settled.outcome.kind}`, {
            person: personOf(settled.settled_by),
            time: formatInstant(settled.settled_at, zone, lng),
            reason: settled.reason,
            quote: settled.outcome.kind === "corrected" ? settled.outcome.quote : "",
            binding: settled.outcome.kind === "corrected" ? t(`doubts.binding.name.${settled.outcome.binding}`) : "",
          })}
        </p>
      )}
      {!settled && requirement.superseded !== null && <p className="text-ink-2 text-sm">{t("doubts.clauseGone")}</p>}
      {children}
    </li>
  );
}

function SettledDoubts({ desk, doubts }: { desk: AuthorityDesk; doubts: Doubt[] }) {
  const list = useFirstRows(doubts);
  return (
    <>
      <ol className="flex flex-col">
        {list.rows.map((doubt) => (
          <DoubtEntry key={doubt.doubt_id} desk={desk} doubt={doubt} />
        ))}
      </ol>
      <MoreRows list={list} />
    </>
  );
}

/** What the Bid Manager or the Authority called wrong in the AI's work, and what the Authority found (FR-107). */
export function DoubtsPanel({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { role, key_id } = useSession();
  const open = openDoubts(desk);
  // A flag goes with its clause: once an addendum or the Authority replaces the clause, nobody has to settle it.
  const past = desk.doubts.filter((doubt) => !open.includes(doubt)).toReversed();
  const [hasSettled, setHasSettled] = useState(false);
  const list = useFirstRows(open);
  const canChange = isBeforeSubmission(desk.tender.status);
  const requirementOf = (doubt: Doubt) => desk.requirements.find((r) => r.req_id === doubt.req_id);
  return (
    <Panel
      id={DOUBTS_ID}
      tabIndex={-1}
      title={t("doubts.title")}
      subtitle={t("doubts.count", { count: open.length, n: formatCount(open.length, lng) })}
    >
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("doubts.body")}</p>
      <StatusRegion message={open.length === 0 ? t("doubts.none") : hasSettled ? t("doubts.settle.done") : null} />
      <ol className="flex flex-col">
        {list.rows.map((doubt) => {
          const requirement = requirementOf(doubt);
          const canSettle = canChange && requirement && (role === "authority" || doubt.raised_by === key_id);
          return (
            <DoubtEntry key={doubt.doubt_id} desk={desk} doubt={doubt}>
              {canSettle ? (
                <div className="print:hidden">
                  <SettleForm
                    // The flag moves to the corrected clause, and a form that held the old words would bring them back.
                    key={requirement.req_id}
                    desk={desk}
                    doubt={doubt}
                    requirement={requirement}
                    onSettled={() => {
                      setHasSettled(true);
                      // The form goes away with the flag, and the focus with it.
                      document.getElementById(DOUBTS_ID)?.focus({ preventScroll: true });
                    }}
                  />
                </div>
              ) : (
                <p className="text-ink-2 text-sm">{t(canChange ? "doubts.waits" : "doubts.tooLate")}</p>
              )}
            </DoubtEntry>
          );
        })}
      </ol>
      <MoreRows list={list} />
      {past.length > 0 && (
        <Disclosure title={t("doubts.showSettled")}>
          <SettledDoubts desk={desk} doubts={past} />
        </Disclosure>
      )}
    </Panel>
  );
}
