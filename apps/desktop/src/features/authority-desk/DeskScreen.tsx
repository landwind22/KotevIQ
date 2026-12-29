import { useSuspenseQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { decidingScore } from "../../bindings/gates";
import type { AuthorityDesk, TenderId } from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { OpenDoubtsNotice } from "../../shared/doubts";
import { asLanguage, formatCount, formatPercent, formatRecent } from "../../shared/i18n/format";
import { openItems } from "../../shared/missing-items";
import { SentBackNotice } from "../../shared/release-reviews";
import { VerdictChip } from "../../shared/ui/band";
import { Countdown } from "../../shared/ui/Countdown";
import { BlockedIcon } from "../../shared/ui/icons";
import { Panel } from "../../shared/ui/panel";
import { ActionBucket } from "./ActionBucket";
import { SectionReadinessTable } from "./SectionReadiness";

const PUBLISHED = new Set(["published", "with_authority", "reviewed"]);

/** Where each tile's inputs are on this screen (FR-42): the tile's number takes the user there. */
const TARGET = { sections: "desk-sections", gates: "desk-gates", bucket: "desk-bucket" } as const;

function showInputs(id: string) {
  const target = document.getElementById(id);
  target?.scrollIntoView?.({ block: "start" });
  target?.focus({ preventScroll: true });
}

function BlockedBanner({ desk }: { desk: AuthorityDesk }) {
  const { t } = useTranslation();
  const requirements = new Map(desk.requirements.map((r) => [r.req_id, r]));
  const sections = new Map(desk.sections.map((s) => [s.section_id, s]));
  const people = new Map(desk.key_holders.map((k) => [k.key_id, k.person]));
  const gates = desk.readiness.sections.flatMap((s) =>
    s.lines.filter((l) => l.blocks_gate).map((l) => ({ line: l, section: sections.get(s.section_id) })),
  );
  return (
    <section
      id={TARGET.gates}
      tabIndex={-1}
      aria-labelledby="blocked-title"
      className="hatch scroll-mt-4 border-2 border-nogo p-1.5"
    >
      <div className="flex flex-wrap items-start gap-x-6 gap-y-2 bg-nogo-wash px-4 py-3 text-ink">
        <h2 id="blocked-title" className="flex items-center gap-2 font-semibold text-xl text-nogo tracking-wide">
          <BlockedIcon size={22} />
          {t("band.blocked")}
        </h2>
        <div className="flex min-w-[min(100%,13rem)] flex-1 flex-col gap-1">
          <p className="max-w-[var(--prose-measure)] font-medium">{t("desk.blocked.body", { n: gates.length })}</p>
          <ul className="flex max-w-[var(--prose-measure)] flex-col gap-1 text-sm">
            {gates.map(({ line, section }) => {
              const requirement = requirements.get(line.req_id);
              const lead = section && people.get(section.owner_key_id);
              return (
                <li key={line.req_id}>
                  <span className="font-semibold">
                    {section ? t(`department.${section.department}`) : ""}
                    {lead && `, ${lead}`}
                  </span>{" "}
                  {requirement &&
                    t("desk.blocked.line", {
                      clause: t("explain.clause", { clause: requirement.clause_ref ?? "?", page: requirement.page }),
                      quote: requirement.quote,
                    })}
                </li>
              );
            })}
          </ul>
        </div>
      </div>
    </section>
  );
}

function Tile({
  label,
  show,
  target,
  value,
  tone = "",
  icon,
  note,
  children,
}: {
  label: string;
  show: string;
  target: string;
  value: string;
  tone?: string;
  icon?: ReactNode;
  note?: string;
  children?: ReactNode;
}) {
  return (
    <div className="row-span-3 grid grid-rows-subgrid gap-1 bg-sheet px-4 py-3">
      <dt className="text-ink-2 text-sm">{label}</dt>
      <dd className="flex flex-wrap content-start items-center gap-x-3 gap-y-1">
        <button
          type="button"
          aria-label={show}
          onClick={() => showInputs(target)}
          className={`inline-flex min-h-[var(--control-min-h)] min-w-[var(--control-min-h)] items-center gap-1.5 rounded-sm px-1 font-display font-semibold text-3xl leading-[1.15] tracking-tight underline decoration-2 decoration-dotted underline-offset-6 hover:bg-paper ${tone}`}
        >
          {icon}
          <span>{value}</span>
        </button>
        {children}
      </dd>
      {note && <dd className="text-ink-2 text-xs">{note}</dd>}
    </div>
  );
}

function Tiles({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const now = useNow();
  const zone = useSession().time_zone;
  const { readiness } = desk;
  const gates = readiness.sections.reduce((sum, s) => sum + s.gate_open, 0);
  const missing = openItems(desk).length;
  const published = desk.sections.filter((s) => PUBLISHED.has(s.status)).length;
  const score = decidingScore(readiness.rule, readiness.score?.basis_points ?? null, readiness.others_basis_points);
  const scored = score.basisPoints === null ? "–" : formatPercent(score.basisPoints, lng);
  const publishedValue = t("desk.tiles.publishedValue", {
    published: formatCount(published, lng),
    total: formatCount(desk.sections.length, lng),
  });
  return (
    <dl className="grid grid-cols-1 gap-px border border-rule-strong bg-rule-strong sm:grid-cols-2 lg:grid-cols-4">
      <Tile
        label={t(`desk.tiles.score.${score.of}`)}
        show={t(`desk.tiles.show.score.${score.of}`, { value: scored })}
        target={TARGET.sections}
        value={scored}
        note={t("desk.tiles.computed", { time: formatRecent(readiness.computed_at, now, zone, lng) })}
      >
        <VerdictChip
          score={readiness.score}
          blocked={readiness.blocked}
          held={readiness.open_critical > 0}
          grade={readiness.grade}
        />
      </Tile>
      <Tile
        label={t("desk.tiles.gates")}
        show={t("desk.tiles.show.gates", { value: formatCount(gates, lng) })}
        target={gates > 0 ? TARGET.gates : TARGET.sections}
        value={formatCount(gates, lng)}
        tone={gates > 0 ? "text-nogo" : ""}
        icon={gates > 0 ? <BlockedIcon size={20} /> : undefined}
      />
      <Tile
        label={t("desk.tiles.missing")}
        show={t("desk.tiles.show.missing", { value: formatCount(missing, lng) })}
        target={TARGET.bucket}
        value={formatCount(missing, lng)}
      />
      <Tile
        label={t("desk.tiles.published")}
        show={t("desk.tiles.show.published", { value: publishedValue })}
        target={TARGET.sections}
        value={publishedValue}
      />
    </dl>
  );
}

/** The Authority Desk home: how long is left, how ready we are, and what is missing. */
export function DeskScreen({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const { data: desk } = useSuspenseQuery({
    queryKey: ["desk", tenderId],
    queryFn: () => api.authorityDesk({ tenderId }),
    refetchInterval: 30_000,
  });
  const { tender } = desk;
  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2">
        <div className="flex flex-col gap-1">
          <h1 className="font-semibold text-2xl leading-tight">{tender.title}</h1>
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
            <span>
              {[tender.buyer, tender.reference_no && t("desk.reference", { ref: tender.reference_no })]
                .filter(Boolean)
                .join(", ")}
            </span>
            {tender.critical && <span className="font-semibold text-ink">{t("desk.critical")}</span>}
          </p>
        </div>
      </header>
      <Countdown deadline={tender.confirmed?.deadline ?? null} userZone={session.time_zone} />
      <SentBackNotice desk={desk} />
      {desk.readiness.blocked && <BlockedBanner desk={desk} />}
      <OpenDoubtsNotice desk={desk} />
      <Tiles desk={desk} />
      <div className="grid grid-cols-1 gap-[var(--grid-gap)] xl:grid-cols-[3fr_2fr]">
        <Panel id={TARGET.sections} tabIndex={-1} title={t("desk.sections.title")}>
          <SectionReadinessTable desk={desk} />
        </Panel>
        <Panel id={TARGET.bucket} tabIndex={-1} title={t("bucket.title")}>
          <ActionBucket desk={desk} />
        </Panel>
      </div>
    </div>
  );
}
