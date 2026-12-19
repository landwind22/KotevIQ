import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, PlainDate, Requirement, ScoreLine, SectionReadiness } from "../../bindings/schema";
import { useNow } from "../../shared/core";
import {
  asLanguage,
  formatPercent,
  formatPlainDate,
  formatWeight,
  type Language,
  tenderToday,
} from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Expiry } from "../../shared/ui/expiry";
import { BlockedIcon } from "../../shared/ui/icons";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";

type Row = SectionReadiness & { section: AuthorityDesk["sections"][number] | undefined; lead: string | undefined };

function rows(desk: AuthorityDesk): Row[] {
  const sections = new Map(desk.sections.map((s) => [s.section_id, s]));
  const people = new Map(desk.key_holders.map((k) => [k.key_id, k.person]));
  return desk.readiness.sections.map((r) => {
    const section = sections.get(r.section_id);
    return { ...r, section, lead: section && people.get(section.owner_key_id) };
  });
}

/** Unmet gates first, then the lowest scores, then the heaviest weights. */
const SCORE_ORDER = { zero: 0, half: 1, full: 2 } as const;
function byConcern(a: ScoreLine, b: ScoreLine): number {
  return (
    Number(b.blocks_gate) - Number(a.blocks_gate) || SCORE_ORDER[a.score] - SCORE_ORDER[b.score] || b.weight - a.weight
  );
}

function Bar({ row, desk }: { row: Row; desk: AuthorityDesk }) {
  const { go_bp, intermediate_bp } = desk.readiness.thresholds;
  const fill = row.score === null ? 0 : row.score.basis_points / 100;
  const tone = { go: "bg-go", intermediate: "bg-mid", no_go: "bg-nogo" }[row.score?.band ?? "no_go"];
  return (
    <div aria-hidden="true" className="relative h-2.5 w-full min-w-24 border border-rule-strong bg-paper">
      <div className={`h-full ${tone}`} style={{ width: `${fill}%` }} />
      {[intermediate_bp, go_bp].map((bp) => (
        <span key={bp} className="absolute -top-1 -bottom-1 w-px bg-ink" style={{ left: `${bp / 100}%` }} />
      ))}
    </div>
  );
}

function Evidence({
  requirement,
  lng,
  today,
}: {
  requirement: Requirement | undefined;
  lng: Language;
  today: PlainDate;
}) {
  const { t } = useTranslation();
  if (!requirement) return null;
  if (requirement.override_reason) {
    return <p className="text-ink-2">{t("explain.authorityReason", { reason: requirement.override_reason })}</p>;
  }
  if (requirement.evidence.length === 0) return <p className="text-ink-2">{t("explain.noEvidence")}</p>;
  return (
    <ul className="text-ink-2">
      {requirement.evidence.map((e) => (
        <li key={e.evidence_id}>
          {t(`evidenceForm.${e.form}`)}
          {e.doc_date && `, ${t("explain.dated", { date: formatPlainDate(e.doc_date, lng) })}`}
          {e.expires_on && <Expiry on={e.expires_on} today={today} />}
        </li>
      ))}
    </ul>
  );
}

function Explanation({ row, desk }: { row: Row; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const requirements = new Map(desk.requirements.map((r) => [r.req_id, r]));
  const name = row.section ? t(`department.${row.section.department}`) : "";
  const today = tenderToday(useNow(), desk.tender.confirmed?.deadline.tz);
  return (
    <Dialog.Portal>
      <Dialog.Overlay className="fixed inset-0 bg-scrim" />
      <Dialog.Content className="fixed inset-y-0 right-0 flex w-full max-w-3xl flex-col overflow-y-auto border-rule-strong border-l bg-sheet p-6 shadow-xl">
        <div className="flex items-start justify-between gap-4">
          <Dialog.Title className="font-semibold text-xl">
            {row.score === null
              ? t("explain.titleUnscored", { section: name })
              : t("explain.title", { section: name, score: formatPercent(row.score.basis_points, lng) })}
          </Dialog.Title>
          <Dialog.Close asChild>
            <Button>{t("explain.close")}</Button>
          </Dialog.Close>
        </div>
        <Dialog.Description className="mt-1 text-ink-2 text-sm">
          {row.lines.length === 0 ? t("explain.nothingToScore") : t("explain.basis")}
        </Dialog.Description>
        {row.lines.length > 0 && (
          <table className="mt-4 w-full border-collapse text-left text-sm">
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("explain.requirement")}
                </th>
                <th scope="col" className="py-2 pr-3 text-right font-medium">
                  {t("explain.weight")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("explain.score")}
                </th>
                <th scope="col" className="py-2 pr-3 font-medium">
                  {t("explain.why")}
                </th>
                <th scope="col" className="py-2 font-medium">
                  {t("sourceViewer.title")}
                </th>
              </tr>
            </thead>
            <tbody>
              {[...row.lines].sort(byConcern).map((line) => {
                const requirement = requirements.get(line.req_id);
                return (
                  <tr key={line.req_id} className="border-rule border-b align-top">
                    <td className="py-2 pr-3">
                      {line.blocks_gate && (
                        <span className="mb-1 inline-flex items-center gap-1 font-semibold text-nogo text-xs">
                          <BlockedIcon />
                          {t("explain.gate")}
                        </span>
                      )}
                      <p className="text-ink-2">
                        {t("explain.clause", {
                          clause: requirement?.clause_ref ?? "?",
                          page: requirement?.page ?? "?",
                        })}
                      </p>
                      <p>{requirement?.quote}</p>
                    </td>
                    <td className="py-2 pr-3 text-right">{formatWeight(line.weight, lng)}</td>
                    <td className="py-2 pr-3 whitespace-nowrap">{t(`score.${line.score}`)}</td>
                    <td className="py-2 pr-3">
                      <p className="font-medium">{t(`reason.${line.reason}`)}</p>
                      <Evidence requirement={requirement} lng={lng} today={today} />
                    </td>
                    <td className="py-2 whitespace-nowrap">
                      {requirement && (
                        <SourceClauseButton
                          docId={requirement.doc_id}
                          page={requirement.page}
                          label={t("sourceViewer.openShort", {
                            clause: requirement.clause_ref ?? "?",
                            page: requirement.page,
                          })}
                        />
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </Dialog.Content>
    </Dialog.Portal>
  );
}

/** Readiness per section with its verdict. Every percentage opens the requirements behind it (FR-42). */
export function SectionReadinessTable({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  // A data table may scroll sideways in its own frame (WCAG 1.4.10) rather than spill out of the panel.
  return (
    <div className="overflow-x-auto">
      <table className="w-full border-collapse text-left text-sm">
        <caption className="sr-only">{t("desk.sections.caption")}</caption>
        <thead className="border-rule-strong border-b text-ink-2">
          <tr>
            <th scope="col" className="py-2 pr-3 font-medium">
              {t("desk.sections.section")}
            </th>
            <th scope="col" className="w-full py-2 pr-3 font-medium">
              {t("desk.sections.readiness")}
            </th>
            <th scope="col" className="py-2 pr-3 text-right font-medium">
              {t("desk.sections.score")}
            </th>
            <th scope="col" className="py-2 font-medium">
              {t("desk.sections.verdict")}
            </th>
          </tr>
        </thead>
        <tbody>
          {rows(desk).map((row) => {
            const name = row.section ? t(`department.${row.section.department}`) : t("desk.sections.unknown");
            const shown = row.score === null ? null : formatPercent(row.score.basis_points, lng);
            return (
              <tr key={row.section_id} className={`border-rule border-b ${row.gate_open > 0 ? "bg-nogo-wash" : ""}`}>
                <th scope="row" className="min-w-44 py-2.5 pr-3 text-left align-top font-normal">
                  <span className="block font-semibold">{name}</span>
                  <span className="block text-ink-2 text-xs">
                    {row.lead}
                    {row.section && `, ${t(`sectionStatus.${row.section.status}`)}`}
                  </span>
                </th>
                <td className="py-2.5 pr-3 align-middle">
                  <Bar row={row} desk={desk} />
                </td>
                <td className="py-2.5 pr-3 text-right align-middle">
                  <Dialog.Root>
                    {/* The name carries the visible percentage, so "click 37 percent" works by voice (WCAG 2.5.3). */}
                    <Dialog.Trigger
                      aria-label={t("desk.sections.explain", { section: name, score: shown ?? t("band.unscored") })}
                      className="min-h-8 min-w-12 rounded-sm px-1 font-semibold text-base underline decoration-dotted underline-offset-4 hover:bg-paper"
                    >
                      {shown ?? "–"}
                    </Dialog.Trigger>
                    <Explanation row={row} desk={desk} />
                  </Dialog.Root>
                </td>
                <td className="py-2.5 align-middle">
                  <span className="flex flex-col items-start gap-1">
                    <VerdictChip score={row.score} blocked={row.gate_open > 0} />
                    {row.gate_open > 0 && (
                      <span className="text-nogo text-xs">{t("desk.sections.gates", { n: row.gate_open })}</span>
                    )}
                    {row.lines.length === 0 && (
                      <span className="font-semibold text-mid text-xs">{t("desk.sections.noRequirements")}</span>
                    )}
                  </span>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
