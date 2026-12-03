import { useSuspenseQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { PlainDate, Requirement, ScoreLine, SectionWorkspace, TenderId } from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { tenderToday } from "../../shared/i18n/format";
import { VerdictChip } from "../../shared/ui/band";
import { Button } from "../../shared/ui/button";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { Expiry } from "../../shared/ui/expiry";
import { BlockedIcon, GoIcon, IntermediateIcon, NoGoIcon, PageIcon, UnscoredIcon } from "../../shared/ui/icons";
import { MaterialItem } from "../../shared/ui/material";

const STATUS_LOOK: Record<Requirement["status"], ChipLook> = {
  extracted: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong border-dashed" },
  assigned: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong" },
  in_progress: { icon: IntermediateIcon, className: "text-mid border-mid" },
  met: { icon: GoIcon, className: "text-go border-go" },
  partly_met: { icon: IntermediateIcon, className: "text-mid border-mid" },
  not_met: { icon: NoGoIcon, className: "text-nogo border-nogo" },
  not_found: { icon: NoGoIcon, className: "text-nogo border-nogo" },
};

function SourceButton({ requirement, workspace }: { requirement: Requirement; workspace: SectionWorkspace }) {
  const { t } = useTranslation();
  const api = useApi();
  const doc = workspace.documents.find((d) => d.doc_id === requirement.doc_id);
  const label = t("workspace.openSource", {
    clause: requirement.clause_ref ?? "?",
    page: requirement.page,
    document: doc?.file_name ?? t("workspace.unknownDocument"),
  });
  return (
    <Button onClick={() => api.openSource({ docId: requirement.doc_id, page: requirement.page })}>
      <PageIcon />
      {label}
    </Button>
  );
}

const QUALIFIES_A_MET_CLAIM: Record<ScoreLine["reason"], boolean> = {
  met_with_evidence: false,
  met_by_authority_reason: true,
  met_but_evidence_expired: true,
  met_without_evidence: true,
  partly_met: false,
  not_met: false,
  not_found: false,
  not_answered_yet: false,
};

function RequirementRow({
  requirement,
  line,
  workspace,
  today,
}: {
  requirement: Requirement;
  line: ScoreLine | undefined;
  workspace: SectionWorkspace;
  today: PlainDate;
}) {
  const { t } = useTranslation();
  const material = workspace.material.filter((m) => m.req_id === requirement.req_id);
  const blocks = line?.blocks_gate === true;
  const reason = line && QUALIFIES_A_MET_CLAIM[line.reason] ? line.reason : null;
  return (
    <li
      className={`flex flex-col gap-2 border-rule border-b py-3 last:border-b-0 ${blocks ? "-mx-4 bg-nogo-wash px-4" : ""}`}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Chip look={STATUS_LOOK[requirement.status]}>{t(`requirementStatus.${requirement.status}`)}</Chip>
        {requirement.pass_fail && (
          <span className="font-semibold text-ink text-xs tracking-wide">{t("workspace.passFail")}</span>
        )}
        <SourceButton requirement={requirement} workspace={workspace} />
      </div>
      {(blocks || reason) && (
        <p className="flex flex-wrap items-center gap-x-2 text-sm">
          {blocks && (
            <span className="inline-flex items-center gap-1 font-semibold text-nogo">
              <BlockedIcon />
              {t("bucket.blocker")}
            </span>
          )}
          {reason && <span className="font-medium">{t(`reason.${reason}`)}</span>}
        </p>
      )}
      <p className="max-w-[75ch]">{requirement.quote}</p>
      <p className="text-ink-2 text-xs">
        {requirement.evidence.length === 0
          ? t("explain.noEvidence")
          : requirement.evidence.map((e, i) => (
              <span key={e.evidence_id}>
                {i > 0 && "; "}
                {t(`evidenceForm.${e.form}`)}
                {e.expires_on && <Expiry on={e.expires_on} today={today} />}
              </span>
            ))}
      </p>
      {material.length > 0 && (
        <div>
          <h3 className="text-ink-2 text-xs">{t("workspace.material")}</h3>
          <ul className="mt-1 flex flex-col gap-1">
            {material.map((m) => (
              <MaterialItem key={`${m.origin}:${m.title}`} item={m} />
            ))}
          </ul>
        </div>
      )}
    </li>
  );
}

/** A department lead's own section: its requirements, status, and one click to each source clause. */
export function SectionWorkspaceScreen({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const now = useNow();
  const { data: workspace } = useSuspenseQuery({
    queryKey: ["my-section", tenderId],
    queryFn: () => api.mySection({ tenderId }),
  });
  const live = workspace.requirements.filter((r) => r.superseded === null);
  const lines = new Map(workspace.readiness.lines.map((l) => [l.req_id, l]));
  const deadline = workspace.tender.confirmed?.deadline ?? null;
  const today = tenderToday(now, deadline?.tz);
  return (
    <div className="flex flex-col gap-4">
      <header>
        <p className="text-ink-2 text-sm">{workspace.tender.title}</p>
        <h1 className="font-semibold text-2xl">
          {t("workspace.title", { section: t(`department.${workspace.section.department}`) })}
        </h1>
        <p className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
          {t(`sectionStatus.${workspace.section.status}`)}
          <VerdictChip score={workspace.readiness.score} blocked={workspace.readiness.gate_open > 0} />
        </p>
      </header>
      <Countdown deadline={deadline} userZone={session.time_zone} />
      <section aria-labelledby="requirements-title" className="border border-rule-strong bg-sheet px-4 pt-3">
        <h2 id="requirements-title" className="font-semibold text-lg">
          {t("workspace.requirements")}
        </h2>
        {live.length === 0 ? (
          <p className="py-3 text-ink-2 text-sm">{t("workspace.none")}</p>
        ) : (
          <ul>
            {live.map((r) => (
              <RequirementRow
                key={r.req_id}
                requirement={r}
                line={lines.get(r.req_id)}
                workspace={workspace}
                today={today}
              />
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
