import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { AuthorityDesk, ReleaseRule, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { useOpenDoubtsText } from "../../shared/doubts";
import { asLanguage, formatCount, formatInstant, formatNames, formatPercent } from "../../shared/i18n/format";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, TextArea, TextInput } from "../../shared/ui/field";
import { AlertIcon, BlockedIcon, GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** The least score that a rule starts with when the bid does not have it yet, in percent. */
const START_AT = 90;
const KINDS = ["others", "overall"] as const satisfies readonly ReleaseRule["kind"][];

/** The core keeps each component as its name, then the other words for it, with a semicolon between them. */
const nameOf = (entered: string): string => entered.split(";")[0] ?? entered;

const NUMBER = /^\(?\d[\d.]*[.):–-]?$/u;

/** The first cell with a word, and the next one too when a semicolon says that other words for the same thing follow. */
function nameIn(cells: string[]): string {
  const first = cells.findIndex((cell) => /\p{L}{2}/u.test(cell));
  if (first < 0) return "";
  let last = first;
  while (last + 1 < cells.length && cells[last]?.endsWith(";")) last += 1;
  return cells.slice(first, last + 1).join(" ");
}

/**
 * The components in the lines of the form, one for each line. A row that was copied from a table holds tabs: its first
 * cell with a word names the component, and the others say who, when or how. A list whose lines count up from 1 loses
 * the numbers, because "1 Bid bond" is the bid bond. So does a table, and there a first row of several cells without a
 * number holds the names of the columns.
 */
export function entriesOf(lines: string): string[] {
  const rows = lines
    .split("\n")
    .map((line) => line.split("\t").map((cell) => cell.trim()))
    .filter((cells) => cells.some(Boolean));
  const isNumbered = (cells: string[] | undefined) =>
    cells !== undefined && cells.length > 1 && NUMBER.test(cells[0] ?? "");
  const hasHeader = (rows[0]?.length ?? 0) > 1 && !isNumbered(rows[0]) && isNumbered(rows[1]);
  const entries = rows.slice(hasHeader ? 1 : 0).flatMap((cells) => {
    const name = cells.length < 2 ? cells[0] : nameIn(cells);
    return name ? [name] : [];
  });
  const countsUp = entries.length > 1 && entries.every((entry, at) => /^(\d+)\s/u.exec(entry)?.[1] === String(at + 1));
  return countsUp ? entries.map((entry) => entry.replace(/^\d+\s+(?:[-–—:]\s+)?/u, "")) : entries;
}

function RulesForm({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const group = useId();
  const alertId = useId();
  const rule = desk.rules.from_last_bid?.release ?? desk.readiness.rule;
  const [kind, setKind] = useState(rule.kind);
  const [percent, setPercent] = useState(String(rule.at_least_bp / 100));
  const [lines, setLines] = useState((desk.rules.from_last_bid ?? desk.rules).components.join("\n"));
  // The answer can take a while, and the person may go on typing.
  const [isEditedSince, setIsEditedSince] = useState(false);
  const save = useMutation({
    mutationFn: (sent: { kind: ReleaseRule["kind"]; percent: string; lines: string }) =>
      api.setBidRules({
        tenderId,
        rule: sent.kind,
        leastBp: Math.round(Number(sent.percent) * 100),
        components: entriesOf(sent.lines),
      }),
    onSuccess: async (updated, sent) => {
      await showReply(queryClient, ["desk", tenderId], updated);
      // The core joins lines that share a name, so the form shows what it kept.
      setLines((now) => (now === sent.lines ? updated.rules.components.join("\n") : now));
      for (const queryKey of [["readiness-detail", tenderId], ["final-polish", tenderId], ["my-section"]]) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });
  const changed = () => {
    if (save.isPending) setIsEditedSince(true);
    else save.reset();
  };
  const invalid = save.error instanceof CoreRefusal && save.error.code === "invalid";
  let failure: string | null = null;
  if (save.isError) failure = t(invalid ? "readiness.rules.invalid" : "readiness.rules.failed");
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (save.isPending) return;
        setIsEditedSince(false);
        save.mutate({ kind, percent, lines });
      }}
    >
      <fieldset className="flex min-w-0 flex-col gap-2">
        <legend className="font-medium text-ink-2 text-xs">{t("readiness.rules.choose")}</legend>
        {KINDS.map((option) => (
          <label key={option} className="flex min-h-[var(--control-min-h)] items-center gap-2 text-sm">
            <input
              type="radio"
              name={group}
              value={option}
              checked={kind === option}
              onChange={() => {
                setKind(option);
                setPercent(String(rule.kind === option ? rule.at_least_bp / 100 : START_AT));
                changed();
              }}
            />
            <span className="max-w-[var(--prose-measure)]">{t(`readiness.rules.option.${option}`)}</span>
          </label>
        ))}
      </fieldset>
      <Field label={t("readiness.rules.least")} hint={t("readiness.rules.leastHint")}>
        <TextInput
          type="number"
          required
          min={70}
          max={100}
          step={1}
          value={percent}
          onChange={(event) => {
            setPercent(event.target.value);
            changed();
          }}
        />
      </Field>
      <Field
        label={t("readiness.rules.components")}
        hint={t("readiness.rules.componentsHint")}
        refusedBy={invalid ? alertId : undefined}
        className="w-full max-w-[var(--prose-measure)]"
      >
        <TextArea
          rows={6}
          value={lines}
          onChange={(event) => {
            setLines(event.target.value);
            changed();
          }}
        />
      </Field>
      <Button type="submit" disabled={save.isPending}>
        {t("readiness.rules.save")}
      </Button>
      <StatusRegion
        tone="go"
        message={save.isSuccess ? t(isEditedSince ? "readiness.rules.savedEarlier" : "readiness.rules.saved") : null}
      />
      <InlineAlert id={alertId} message={failure} />
    </form>
  );
}

function Changes({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  const people = new Map(desk.key_holders.map((k) => [k.key_id, k.person]));
  return (
    <ol className="flex flex-col gap-2">
      {desk.rules.changes.toReversed().map(({ rules, changed_by, changed_at }) => (
        <li key={changed_at} className="flex flex-col gap-0.5 border border-rule bg-paper px-3 py-2 text-xs">
          <p className="font-semibold text-ink">
            {people.get(changed_by) ?? t("bucket.unknownOwner")}, {formatInstant(changed_at, session.time_zone, lng)}
          </p>
          <p>
            {t(`readiness.rules.now.${rules.release.kind}`, { least: formatPercent(rules.release.at_least_bp, lng) })}
          </p>
          <p className="text-ink-2">
            {rules.components.length === 0
              ? t("readiness.rules.noComponents")
              : t("readiness.rules.listed", { names: formatNames(rules.components.map(nameOf), lng) })}
          </p>
        </li>
      ))}
    </ol>
  );
}

function StandingChip({ readiness: { blocked, ready, good } }: { readiness: AuthorityDesk["readiness"] }) {
  const { t } = useTranslation();
  let look: ChipLook = { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" };
  if (blocked) look = { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" };
  if (ready) look = { icon: GoIcon, className: "text-go bg-go-wash border-go" };
  const standing = good ? "good" : "notReady";
  return (
    <Chip wrap look={look}>
      {t(`readiness.rules.${ready ? "ready" : standing}`)}
    </Chip>
  );
}

/** When this bid may be released and what it cannot do without, for everyone who runs it (FR-41, FR-95). */
export function BidRulesPanel({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { role } = useSession();
  const { score, others_basis_points, rule, open_critical, close_call } = desk.readiness;
  const { components, not_in_tender, changes, from_last_bid } = desk.rules;
  const shown = (basisPoints: number | null | undefined) =>
    basisPoints == null ? t("band.unscored") : formatPercent(basisPoints, lng);
  const { status } = desk.tender;
  const openDoubts = useOpenDoubtsText(desk);
  const canChange = role === "authority" && (status === "draft" || status === "open" || status === "with_authority");
  return (
    <Panel title={t("readiness.rules.title")} headerAction={<StandingChip readiness={desk.readiness} />}>
      <p className="max-w-[var(--prose-measure)] text-sm">
        {t(`readiness.rules.now.${rule.kind}`, { least: formatPercent(rule.at_least_bp, lng) })} {openDoubts}
      </p>
      <dl className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        {(
          [
            [
              "gates",
              formatCount(
                desk.readiness.sections.reduce((sum, sec) => sum + sec.gate_open, 0),
                lng,
              ),
            ],
            ["whole", shown(score?.basis_points)],
            ["others", shown(others_basis_points)],
          ] as const
        ).map(([name, value]) => (
          <div key={name} className="border border-rule bg-paper px-3 py-2 text-xs">
            <dt className="text-ink-2">{t(`readiness.rules.figure.${name}`)}</dt>
            <dd className="font-semibold text-sm">{value}</dd>
          </div>
        ))}
      </dl>
      {open_critical > 0 && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 font-medium text-mid text-sm">
          <AlertIcon />
          {t("readiness.rules.openCritical", { count: open_critical, n: formatCount(open_critical, lng) })}
        </p>
      )}
      {close_call && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 text-mid text-sm">
          <AlertIcon />
          {t("readiness.rules.closeCall", { least: formatPercent(rule.at_least_bp, lng) })}
        </p>
      )}
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
        {components.length === 0
          ? t("readiness.rules.noComponents")
          : t("readiness.rules.listed", { names: formatNames(components.map(nameOf), lng) })}
      </p>
      {not_in_tender.length > 0 && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 text-mid text-sm">
          <AlertIcon />
          {t("readiness.rules.notInTender", { names: formatNames(not_in_tender, lng) })}
        </p>
      )}
      {canChange && from_last_bid !== null && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-2 text-mid text-sm">
          <AlertIcon />
          {t(`readiness.rules.fromLastBid.${status === "draft" ? "draft" : "open"}`)}
        </p>
      )}
      <div className="print:hidden">
        {canChange && (
          <Disclosure title={t("readiness.rules.change")}>
            <RulesForm tenderId={tenderId} desk={desk} />
          </Disclosure>
        )}
        {changes.length > 0 && (
          <Disclosure title={t("readiness.rules.history")}>
            <Changes desk={desk} />
          </Disclosure>
        )}
      </div>
    </Panel>
  );
}
