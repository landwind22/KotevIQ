import { useSuspenseQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { PlainDate, Requirement, SectionWorkspace, TenderId } from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { tenderToday } from "../../shared/i18n/format";
import { Countdown } from "../../shared/ui/Countdown";
import { Expiry } from "../../shared/ui/expiry";
import { BlockedIcon, PageIcon } from "../../shared/ui/icons";
import { MaterialItem } from "../../shared/ui/material";

const STATUS_TONE: Record<Requirement["status"], string> = {
  extracted: "text-ink-2 border-rule-strong border-dashed",
  assigned: "text-ink-2 border-rule-strong",
  in_progress: "text-mid border-mid",
  met: "text-go border-go",
  partly_met: "text-mid border-mid",
  not_met: "text-nogo border-nogo",
  not_found: "text-nogo border-nogo",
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
    <button
      type="button"
      onClick={() => api.openSource({ docId: requirement.doc_id, page: requirement.page })}
      className="inline-flex min-h-8 items-center gap-1.5 rounded-sm border border-rule-strong bg-sheet px-2.5 text-left text-sm hover:bg-paper"
    >
      <PageIcon />
      {label}
    </button>
  );
}

/**
 * The core's own rule (kotev-readiness `explain`, `Requirement::blocks_gate`): a "met" claim whose
 * every document has expired scores nothing, and a pass/fail requirement short of full blocks the bid.
 * shortcut: the workspace re-derives this one reason from the core's rule; send each requirement's
 * score line in SectionWorkspace (src-tauri views.rs) and read it here instead.
 */
function expiredClaim(requirement: Requirement, today: PlainDate): boolean {
  return (
    requirement.status === "met" &&
    !requirement.override_reason &&
    requirement.evidence.length > 0 &&
    requirement.evidence.every((e) => e.expires_on !== null && e.expires_on < today)
  );
}

function RequirementRow({
  requirement,
  workspace,
  today,
}: {
  requirement: Requirement;
  workspace: SectionWorkspace;
  today: PlainDate;
}) {
  const { t } = useTranslation();
  const material = workspace.material.filter((m) => m.req_id === requirement.req_id);
  const expired = expiredClaim(requirement, today);
  return (
    <li
      className={`flex flex-col gap-2 border-rule border-b py-3 last:border-b-0 ${expired ? "-mx-4 bg-nogo-wash px-4" : ""}`}
    >
      <div className="flex flex-wrap items-center gap-2">
        <span
          className={`inline-flex min-h-6 items-center rounded-sm border px-2 font-semibold text-xs ${STATUS_TONE[requirement.status]}`}
        >
          {t(`requirementStatus.${requirement.status}`)}
        </span>
        {requirement.pass_fail && (
          <span className="font-semibold text-ink text-xs tracking-wide">{t("workspace.passFail")}</span>
        )}
        <SourceButton requirement={requirement} workspace={workspace} />
      </div>
      {expired && (
        <p className="flex flex-wrap items-center gap-x-2 text-sm">
          {requirement.pass_fail && (
            <span className="inline-flex items-center gap-1 font-semibold text-nogo">
              <BlockedIcon />
              {t("bucket.blocker")}
            </span>
          )}
          <span className="font-medium">{t("reason.met_but_evidence_expired")}</span>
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
  const deadline = workspace.tender.confirmed?.deadline ?? null;
  const today = tenderToday(now, deadline?.tz);
  return (
    <div className="flex flex-col gap-4">
      <header>
        <p className="text-ink-2 text-sm">{workspace.tender.title}</p>
        <h1 className="font-semibold text-2xl">
          {t("workspace.title", { section: t(`department.${workspace.section.department}`) })}
        </h1>
        <p className="text-ink-2 text-sm">{t(`sectionStatus.${workspace.section.status}`)}</p>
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
              <RequirementRow key={r.req_id} requirement={r} workspace={workspace} today={today} />
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
