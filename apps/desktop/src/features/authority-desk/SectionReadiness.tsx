import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import { decidingScore, QUARTERS } from "../../bindings/gates";
import {
  type AuthorityDesk,
  INTERMEDIATE_BP,
  isOpenCritical,
  type PlainDate,
  type Requirement,
  type ScoreLine,
  type SectionReadiness,
} from "../../bindings/schema";
import { useNow } from "../../shared/core";
import { pointsOf } from "../../shared/counting";
import {
  asLanguage,
  formatCount,
  formatPercent,
  formatPlainDate,
  formatWeight,
  type Language,
  tenderToday,
} from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { DrawerPortal } from "../../shared/ui/drawer";
import { Expiry } from "../../shared/ui/expiry";
import { AlertIcon, BlockedIcon } from "../../shared/ui/icons";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { SectionVersionsTable } from "../../shared/ui/workpack-drafts";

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
function byConcern(a: ScoreLine, b: ScoreLine): number {
  return Number(b.blocks_gate) - Number(a.blocks_gate) || QUARTERS[a.score] - QUARTERS[b.score] || b.weight - a.weight;
}

function Bar({ row, desk }: { row: Row; desk: AuthorityDesk }) {
  const { rule } = desk.readiness;
  const fill = (decidingScore(rule, row.score?.basis_points ?? null, row.others_basis_points).basisPoints ?? 0) / 100;
  const tone = { go: "bg-go", intermediate: "bg-mid", no_go: "bg-nogo" }[row.score?.band ?? "no_go"];
  return (
    <div aria-hidden="true" className="relative h-2.5 w-full min-w-24 border border-rule-strong bg-paper">
      <div className={`h-full ${tone}`} style={{ width: `${fill}%` }} />
      {[INTERMEDIATE_BP, rule.at_least_bp].map((bp) => (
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
  const title =
    row.score === null
      ? t("explain.titleUnscored", { section: name })
      : t("explain.title", { section: name, score: formatPercent(row.score.basis_points, lng) });
  const { earned, possible } = pointsOf(row.lines);
  return (
    <DrawerPortal maxWidth="max-w-3xl">
      <div className="flex items-start justify-between gap-4">
        <div className="flex flex-col gap-1">
          <Dialog.Title className="font-semibold text-xl leading-tight">{title}</Dialog.Title>
          <Dialog.Description className="text-ink-2 text-sm">
            {row.lines.length === 0
              ? t("explain.nothingToScore")
              : `${t("explain.basis")} ${t("explain.sum", { earned: formatWeight(earned, lng), possible: formatWeight(possible, lng) })}`}
          </Dialog.Description>
        </div>
        <Dialog.Close asChild>
          <Button>{t("explain.close")}</Button>
        </Dialog.Close>
      </div>
      {row.lines.length > 0 && (
        <DataTable caption={title}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("explain.requirement")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("explain.weight")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("explain.score")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("explain.why")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("sourceViewer.title")}
              </th>
            </tr>
          </thead>
          <tbody>
            {[...row.lines].sort(byConcern).map((line) => {
              const requirement = requirements.get(line.req_id);
              return (
                <tr
                  key={line.req_id}
                  className={`border-rule border-b align-top ${line.blocks_gate ? "bg-nogo-wash" : ""}`}
                >
                  <td className={TD_CLASS}>
                    <div className="flex flex-col gap-1">
                      {line.blocks_gate && (
                        <span className="inline-flex items-center gap-1 font-semibold text-nogo text-xs">
                          <BlockedIcon />
                          {t("explain.gate")}
                        </span>
                      )}
                      <p className="text-ink-2">
                        {t("explain.clause", {
                          clause: requirement?.clause_ref ?? "?",
                          page: requirement ? formatCount(requirement.page, lng) : "?",
                        })}
                      </p>
                      <p className="max-w-[var(--prose-measure)]">{requirement?.quote}</p>
                    </div>
                  </td>
                  <td className={`${TD_CLASS} text-right`}>{formatWeight(line.weight, lng)}</td>
                  <td className={`${TD_CLASS} whitespace-nowrap`}>{t(`score.${line.score}`)}</td>
                  <td className={TD_CLASS}>
                    <p className="font-medium">{t(`reason.${line.reason}`)}</p>
                    <Evidence requirement={requirement} lng={lng} today={today} />
                  </td>
                  <td className={`${TD_CLASS} whitespace-nowrap`}>
                    {requirement && (
                      <SourceClauseButton
                        nested
                        docId={requirement.doc_id}
                        page={requirement.page}
                        label={t("sourceViewer.openShort", {
                          clause: requirement.clause_ref ?? "?",
                          page: formatCount(requirement.page, lng),
                        })}
                      />
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </DataTable>
      )}
      {row.section && (
        <section className="flex flex-col gap-2 border-rule border-t pt-3">
          <h3 className="font-semibold text-sm">{t("workpack.versionsHeading")}</h3>
          <SectionVersionsTable tenderId={desk.tender.tender_id} versions={row.section.versions} />
        </section>
      )}
    </DrawerPortal>
  );
}

/** The verdict on one section, and what holds it. */
function SectionVerdict({ row }: { row: Row }) {
  const { t, i18n } = useTranslation();
  const critical = row.lines.filter(isOpenCritical).length;
  return (
    <span className="flex flex-col items-start gap-1">
      <VerdictChip score={row.score} blocked={row.gate_open > 0} held={critical > 0} />
      {row.gate_open > 0 && (
        <span className="inline-flex items-center gap-1 font-medium text-nogo text-xs">
          <BlockedIcon />
          {t("desk.sections.gates", { n: row.gate_open })}
        </span>
      )}
      {critical > 0 && (
        <span className="inline-flex items-center gap-1 font-medium text-mid text-xs">
          <AlertIcon />
          {t("desk.sections.critical", { n: formatCount(critical, asLanguage(i18n.language)) })}
        </span>
      )}
      {row.lines.length === 0 && (
        <span className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
          <AlertIcon />
          {t("desk.sections.noRequirements")}
        </span>
      )}
    </span>
  );
}

/** Readiness per section with its verdict. Every percentage opens the requirements behind it (FR-42). */
export function SectionReadinessTable({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { kind, at_least_bp } = desk.readiness.rule;
  return (
    <DataTable
      caption={t(`desk.sections.caption.${kind}`, {
        low: formatPercent(INTERMEDIATE_BP, lng),
        go: formatPercent(at_least_bp, lng),
      })}
    >
      <thead className="border-rule-strong border-b text-ink-2">
        <tr>
          <th scope="col" className={TH_CLASS}>
            {t("desk.sections.section")}
          </th>
          <th scope="col" className={`${TH_CLASS} w-full`}>
            {t("desk.sections.readiness")}
          </th>
          <th scope="col" className={`${TH_CLASS} text-right`}>
            {t("desk.sections.score")}
          </th>
          <th scope="col" className={TH_CLASS}>
            {t("desk.sections.verdict")}
          </th>
        </tr>
      </thead>
      <tbody>
        {rows(desk).map((row) => {
          const name = row.section ? t(`department.${row.section.department}`) : t("desk.sections.unknown");
          const shown = row.score === null ? null : formatPercent(row.score.basis_points, lng);
          return (
            <tr
              key={row.section_id}
              className={`border-rule border-b align-top ${row.gate_open > 0 ? "bg-nogo-wash" : ""}`}
            >
              <th scope="row" className={`${ROW_TH_CLASS} min-w-40`}>
                <span className="block font-semibold">{name}</span>
                <span className="block font-normal text-ink-2 text-xs">
                  {row.lead}
                  {row.section && `, ${t(`sectionStatus.${row.section.status}`)}`}
                  {row.section && row.section.versions.length > 0 && (
                    <>
                      {" · "}
                      {t("workpack.versionCount", {
                        count: row.section.versions.length,
                        n: formatCount(row.section.versions.length, lng),
                      })}
                    </>
                  )}
                </span>
              </th>
              <td className={`${TD_CLASS} align-middle`}>
                <Bar row={row} desk={desk} />
              </td>
              <td className={`${TD_CLASS} text-right align-middle`}>
                <Dialog.Root>
                  <Dialog.Trigger
                    aria-label={t("desk.sections.explain", { section: name, score: shown ?? t("band.unscored") })}
                    className="min-h-[var(--control-min-h)] min-w-12 rounded-sm px-1.5 font-semibold text-base underline decoration-dotted underline-offset-4 hover:bg-paper"
                  >
                    {shown ?? "–"}
                  </Dialog.Trigger>
                  <Explanation row={row} desk={desk} />
                </Dialog.Root>
                {kind === "others" && row.score !== null && (
                  <span className="block text-ink-2 text-xs">
                    {row.others_basis_points === null
                      ? t("desk.sections.onlyGates")
                      : t("desk.sections.others", { score: formatPercent(row.others_basis_points, lng) })}
                  </span>
                )}
              </td>
              <td className={`${TD_CLASS} align-middle`}>
                <SectionVerdict row={row} />
              </td>
            </tr>
          );
        })}
      </tbody>
    </DataTable>
  );
}
