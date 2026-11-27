import { useSuspenseQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatPercent } from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { BlockedIcon } from "../../shared/ui/icons";
import { ActionBucket } from "./ActionBucket";
import { Countdown } from "./Countdown";
import { SectionReadinessTable } from "./SectionReadiness";

const PUBLISHED = new Set(["published", "with_authority", "reviewed"]);

function BlockedBanner({ desk }: { desk: AuthorityDesk }) {
  const { t } = useTranslation();
  const requirements = new Map(desk.requirements.map((r) => [r.req_id, r]));
  const sections = new Map(desk.sections.map((s) => [s.section_id, s]));
  const gates = desk.readiness.sections.flatMap((s) =>
    s.lines.filter((l) => l.blocks_gate).map((l) => ({ line: l, section: sections.get(s.section_id) })),
  );
  // The hatched frame marks the banner the way a drawing marks cut material, so BLOCKED reads without colour.
  return (
    <section aria-labelledby="blocked-title" className="hatch border-2 border-nogo p-1.5">
      <div className="flex flex-wrap items-start gap-x-6 gap-y-2 bg-nogo-wash px-4 py-3 text-ink">
        <h2 id="blocked-title" className="flex items-center gap-2 font-bold text-2xl text-nogo tracking-wide">
          <BlockedIcon size={24} />
          {t("band.blocked")}
        </h2>
        <div className="min-w-72 flex-1">
          <p className="font-medium">{t("desk.blocked.body", { n: gates.length })}</p>
          <ul className="mt-1 text-sm">
            {gates.map(({ line, section }) => {
              const requirement = requirements.get(line.req_id);
              return (
                <li key={line.req_id}>
                  <span className="font-semibold">{section ? t(`department.${section.department}`) : ""}</span>
                  {requirement &&
                    ` ${t("explain.clause", { clause: requirement.clause_ref ?? "?", page: requirement.page })}: ${requirement.quote}`}
                </li>
              );
            })}
          </ul>
        </div>
      </div>
    </section>
  );
}

function Tile({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1 border-rule-strong px-4 py-3 not-first:border-l">
      <dt className="text-ink-2 text-sm">{label}</dt>
      <dd className="flex flex-wrap items-center gap-x-3 gap-y-1 font-semibold text-3xl">{children}</dd>
    </div>
  );
}

function Tiles({ desk }: { desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { readiness } = desk;
  const gates = readiness.sections.reduce((sum, s) => sum + s.gate_open, 0);
  const missing = desk.missing_items.filter((m) => m.status === "open" || m.status === "requested").length;
  const published = desk.sections.filter((s) => PUBLISHED.has(s.status)).length;
  return (
    <dl className="grid grid-cols-2 border border-rule-strong bg-sheet lg:grid-cols-4">
      <Tile label={t("desk.tiles.overall")}>
        <span>{readiness.score === null ? "–" : formatPercent(readiness.score.basis_points, lng)}</span>
        <VerdictChip score={readiness.score} blocked={readiness.blocked} />
      </Tile>
      <Tile label={t("desk.tiles.gates")}>
        <span className={gates > 0 ? "text-nogo" : ""}>{formatCount(gates, lng)}</span>
      </Tile>
      <Tile label={t("desk.tiles.missing")}>{formatCount(missing, lng)}</Tile>
      <Tile label={t("desk.tiles.published")}>
        {t("desk.tiles.publishedValue", {
          published: formatCount(published, lng),
          total: formatCount(desk.sections.length, lng),
        })}
      </Tile>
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
    <div className="flex flex-col gap-5">
      <header className="flex flex-wrap items-end justify-between gap-x-6 gap-y-2">
        <div>
          <h1 className="font-semibold text-2xl leading-tight">{tender.title}</h1>
          <p className="text-ink-2 text-sm">
            {[tender.buyer, tender.reference_no && t("desk.reference", { ref: tender.reference_no })]
              .filter(Boolean)
              .join(", ")}
            {tender.critical && <span className="ml-3 font-semibold text-ink">{t("desk.critical")}</span>}
          </p>
        </div>
      </header>
      <Countdown deadline={tender.confirmed?.deadline ?? null} userZone={session.time_zone} />
      {desk.readiness.blocked && <BlockedBanner desk={desk} />}
      <Tiles desk={desk} />
      <div className="grid grid-cols-1 gap-6 xl:grid-cols-[3fr_2fr]">
        <section aria-labelledby="sections-title" className="border border-rule-strong bg-sheet p-4">
          <h2 id="sections-title" className="mb-2 font-semibold text-lg">
            {t("desk.sections.title")}
          </h2>
          <SectionReadinessTable desk={desk} />
        </section>
        <section aria-labelledby="bucket-title" className="border border-rule-strong bg-sheet p-4">
          <h2 id="bucket-title" className="mb-2 font-semibold text-lg">
            {t("bucket.title")}
          </h2>
          <ActionBucket desk={desk} />
        </section>
      </div>
    </div>
  );
}
